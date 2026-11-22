//! Movement costs from owned unit abilities and the facts of a single step.
use super::{Entry, Landing};
use crate::{
    MovementPoints, RouteTier,
    geography::NaturalWonder,
    hex::HexGeometry,
    ids::{PlayerId, PlotId, ReligionId, UnitId},
    model::{Feature, Game, Plot, Unit},
    rules::{Domain, Ruleset, UnitClass, UnitDef},
    tactics,
    visibility::Observation,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub(crate) mod observed;
pub(crate) use observed::Navigation;
use observed::{Facts, Occupant};
mod transit;
pub(crate) use transit::{
    PreparedTransit, TransitBudget, TransitWaypoint, observed_transit_budget,
    observed_transit_edge, prepare_transit,
};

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
    let definition = rules.units.get(unit.kind.as_str())?;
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

impl StepTerrain<'_> {
    fn direct_entry_allowed(&self, capabilities: &super::MovementCapabilities) -> bool {
        self.natural_wonder
            .is_none_or(|wonder| crate::geography::definition(wonder).passable)
            && !(self.from_deck && !super::is_water(self.to) && !self.deck_edge)
            && (self.deck_edge || super::terrain_entry_allowed(capabilities, self.to))
    }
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

/// The movement-relevant ability or religious hostility of a visible foreign unit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ZoneOfControlFact {
    Suppression,
    OpposesReligions(BTreeSet<ReligionId>),
}

impl ZoneOfControlFact {
    pub(crate) fn from_unit(
        definition: &UnitDef,
        unit: &Unit,
        own_religions: &BTreeSet<ReligionId>,
    ) -> Option<Self> {
        if definition.class == UnitClass::Religious {
            if definition.domain != Domain::Land || unit.embarked {
                return None;
            }
            let opposed: BTreeSet<_> = own_religions
                .iter()
                .copied()
                .filter(|&religion| religious_hostility(unit.religion, religion))
                .collect();
            (!opposed.is_empty()).then_some(Self::OpposesReligions(opposed))
        } else {
            unit.promotions
                .contains("suppression")
                .then_some(Self::Suppression)
        }
    }
}

fn religious_hostility(projector: Option<ReligionId>, target: ReligionId) -> bool {
    projector.is_some_and(|religion| religion != target)
}

#[derive(Clone, Copy)]
pub(super) enum ZoneOfControlTarget {
    Military(Domain),
    Religious(ReligionId),
}

impl ZoneOfControlTarget {
    fn target(definition: &UnitDef, unit: &Unit, to_water: bool) -> Option<Self> {
        let domain = if to_water {
            Domain::Sea
        } else {
            definition.domain
        };
        match definition.class {
            UnitClass::Religious if domain == Domain::Land => unit.religion.map(Self::Religious),
            UnitClass::Religious => None,
            _ => Some(Self::Military(domain)),
        }
    }

    fn source_projects(
        self,
        definition: &UnitDef,
        suppression: bool,
        embarked: bool,
        at_war: impl FnOnce() -> bool,
        religious_hostility: impl FnOnce(ReligionId) -> bool,
    ) -> bool {
        match self {
            Self::Religious(religion) => {
                definition.class == UnitClass::Religious
                    && definition.domain == Domain::Land
                    && !embarked
                    && religious_hostility(religion)
            }
            Self::Military(domain) => {
                definition.melee > 0
                    && definition.domain == domain
                    && definition.class != UnitClass::Religious
                    && (definition.exerts_zone_of_control
                        || suppression
                        || !matches!(
                            definition.class,
                            UnitClass::Ranged | UnitClass::Siege | UnitClass::NavalRanged
                        ))
                    && at_war()
            }
        }
    }

    fn crosses_edge(
        self,
        river: impl FnOnce() -> bool,
        land_edge: impl FnOnce() -> bool,
        naval_edge: impl FnOnce() -> bool,
    ) -> bool {
        match self {
            Self::Military(Domain::Sea) => naval_edge(),
            Self::Military(Domain::Land) | Self::Religious(_) => !river() && land_edge(),
            Self::Military(Domain::Air) => false,
        }
    }
}

pub(super) fn truth_zone_of_control(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    to: PlotId,
    target: ZoneOfControlTarget,
    include: impl Fn(UnitId) -> bool,
) -> bool {
    game.units.iter().any(|(id, unit)| {
        unit.owner != owner
            && unit.hp > 0
            && game.board.distance(unit.plot, to) == Some(1)
            && rules
                .units
                .get(unit.kind.as_str())
                .is_some_and(|definition| {
                    target.source_projects(
                        definition,
                        unit.promotions.contains("suppression"),
                        unit.embarked,
                        || super::at_war(game, owner, unit.owner),
                        |religion| religious_hostility(unit.religion, religion),
                    )
                })
            && target.crosses_edge(
                || game.board.is_river_crossing(unit.plot, to),
                || {
                    !(crate::bridges::deck(rules, game, unit.plot)
                        || crate::bridges::deck(rules, game, to))
                        || crate::bridges::land_edge(rules, game, unit.plot, to)
                },
                || crate::canals::naval_edge(rules, game, unit.plot, to),
            )
            && include(id)
    })
}

pub(crate) fn route_edge_cost(from: &Plot, to: &Plot, river: bool) -> Option<MovementPoints> {
    if super::is_water(from) || super::is_water(to) {
        return None;
    }
    let from = from.operational_route();
    let to = to.operational_route();
    // Both land routes must support a bridge to bypass the crossing and terrain costs.
    if river && from.min(to) < RouteTier::Classical {
        return None;
    }
    from.edge_cost(to, river)
}

#[derive(Clone, Copy)]
struct StepCost {
    price: MovementPoints,
    spend_up_to_price: bool,
    stop: bool,
    strict: bool,
}

impl StepCost {
    fn combine(self, peer: Self) -> Self {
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
            } else {
                p.operational_route()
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
                + i32::from(
                    wooded(step.to)
                        || step.to.feature.is_some_and(|feature| {
                            feature == Feature::Marsh || feature.is_fire_affected()
                        }),
                ),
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
    let mut cost = member_cost(rules, game, id, to, false)?.0;
    for peer in tactics::movement_participants(game, id).skip(1) {
        cost = cost.combine(member_cost(rules, game, peer, to, false)?.0);
    }
    Ok(cost.price)
}

/// Nominal price of a passable adjacent terrain edge, before occupancy and borders.
pub(crate) fn direct_terrain_price(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
) -> Option<MovementPoints> {
    let unit = game.units.get(id)?;
    if game.board.distance(unit.plot, to) != Some(1)
        || crate::cliffs::blocked_for(rules, game, unit, to)
    {
        return None;
    }
    let capabilities = super::movement_capabilities(rules, game, id)?;
    let profile = cost_profile(rules, game, id)?;
    let step = truth_step_terrain(rules, game, unit, to, capabilities.domain).ok()?;
    step.direct_entry_allowed(&capabilities)
        .then(|| step_cost(unit, profile, &step, false).price)
}

pub(crate) struct MemberStep {
    pub id: UnitId,
    pub remaining: MovementPoints,
    pub allowance: Option<MovementPoints>,
    pub embarked: bool,
}

pub(crate) enum StepPlan {
    Move {
        member: MemberStep,
        companions: Vec<MemberStep>,
    },
    Stop {
        companions: Vec<UnitId>,
    },
}

pub(crate) fn prepare_step(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
) -> Result<StepPlan, String> {
    let unit = game.units.get(id).ok_or("unknown unit")?;
    if !crate::unit_orders::has_route_domain(rules, unit) {
        return Err("unit requires a domain-specific movement order".into());
    }
    let player = game.players.get(unit.owner).ok_or("unknown unit owner")?;
    let visible = player.visible.contains(&to);
    let group = tactics::escort_group_from(&game.systems.tactics.units, id)?;
    if group.is_some_and(|group| {
        !group.co_located(unit.plot, |peer| game.units.get(peer).map(|unit| unit.plot))
    }) {
        return Err("movement requires all escort members on the same tile".into());
    }
    if group.is_some() && tactics::active_escort(rules, game, id).is_none() {
        return Err("invalid movement formation".into());
    }
    let observed_tunnel = known_tunnel(game, unit.owner, unit.plot, to);
    if game.board.distance(unit.plot, to) != Some(1) && !observed_tunnel {
        return Err("destination is neither adjacent nor a known tunnel exit".into());
    }
    if game.board.distance(unit.plot, to) != Some(1) {
        for member in tactics::movement_participants(game, id) {
            let participant = game.units.get(member).ok_or("missing escort")?;
            if !rules
                .units
                .get(participant.kind.as_str())
                .is_some_and(|def| def.domain == Domain::Land)
                || !known_tunnel(game, unit.owner, participant.plot, to)
            {
                return Err("tunnel traversal requires a land unit and a known exit".into());
            }
        }
    }
    if !visible {
        for member in tactics::movement_participants(game, id) {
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
    match resolve_step(rules, game, id, to, visible, group) {
        Ok(plan) => Ok(plan),
        Err(_) if !visible || observed_tunnel && !truth_tunnel(game, unit.plot, to) => {
            Ok(stopped_step(game, id))
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn stopped_step(game: &Game, id: UnitId) -> StepPlan {
    StepPlan::Stop {
        companions: tactics::movement_participants(game, id).skip(1).collect(),
    }
}

fn resolve_step(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
    visible: bool,
    group: Option<tactics::EscortGroup<'_>>,
) -> Result<StepPlan, String> {
    let (mut cost, mut hidden_block) = member_cost(rules, game, id, to, visible)?;
    for peer in tactics::movement_participants(game, id).skip(1) {
        let (peer_cost, peer_block) = member_cost(rules, game, peer, to, visible)?;
        cost = cost.combine(peer_cost);
        hidden_block |= peer_block;
    }
    if let Some(group) = group {
        let landing = |member| {
            let unit = game.units.get(member).unwrap();
            (unit, crate::bridges::embarked_after(rules, game, unit, to))
        };
        let (anchor, embarked) = landing(group.anchor);
        if !tactics::compatible_escort_members(
            rules,
            anchor,
            embarked,
            group.companions.iter().copied().map(landing),
        ) {
            return Err("destination would break the escort formation".into());
        }
    }
    let step = |id| {
        let unit = game.units.get(id).ok_or("missing movement participant")?;
        member_step(rules, game, id, unit, to, cost)
    };
    let member = step(id)?;
    let companions = tactics::movement_participants(game, id)
        .skip(1)
        .map(step)
        .collect::<Result<_, _>>()?;
    if hidden_block {
        return Ok(stopped_step(game, id));
    }
    Ok(StepPlan::Move { member, companions })
}

fn member_step(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    to: PlotId,
    cost: StepCost,
) -> Result<MemberStep, &'static str> {
    if unit.movement.is_empty() {
        return Err("movement participant has no movement");
    }
    let delta = crate::congress::emergency_movement_bonus(game, unit.owner, to)
        - crate::congress::emergency_movement_bonus(game, unit.owner, unit.plot);
    let budget = unit.movement.with_whole_bonus(delta);
    let allowance = unit
        .movement_start
        .or_else(|| super::unit_stats(rules, game, id).map(|s| s.movement))
        .map(|allowance| allowance.with_whole_bonus(delta));
    if member_affordability(Some(cost), budget, allowance) != Affordability::Affordable {
        return Err("insufficient movement for terrain");
    }
    Ok(MemberStep {
        id,
        remaining: cost.remaining(budget),
        allowance,
        embarked: crate::bridges::embarked_after(rules, game, unit, to),
    })
}

/// Quote a single independent unit at a position in a one-turn route search.
pub(crate) fn quote_homeland_step(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    to: PlotId,
    ignored_combat: &[UnitId],
) -> Option<(MemberStep, Landing)> {
    let profile = cost_profile(rules, game, id)?;
    let (cost, entry) =
        member_cost_for(rules, game, (id, unit, profile), to, true, ignored_combat).ok()?;
    // Concealed blockers are checked again when the chosen step is executed.
    let landing = match entry {
        Entry::Known(landing) => landing,
        Entry::HiddenBlock => Landing::Open,
    };
    let step = member_step(rules, game, id, unit, to, cost).ok()?;
    Some((step, landing))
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
    let Some(def) = rules.units.get(unit.kind.as_str()) else {
        return false;
    };
    border_permission(
        owner.is_none_or(|owner| owner == unit.owner),
        owner.is_some_and(|owner| crate::systems::is_at_war(game, unit.owner, owner)),
        owner.is_some_and(|owner| {
            crate::diplomacy::has_open_borders(rules, game, owner, unit.owner)
        }),
        unit_ignores_closed_borders(rules, game, unit, def.class),
    )
}

pub(crate) fn observed_territorial_entry_allowed(
    rules: &Ruleset,
    o: &Observation,
    id: UnitId,
    unit: &Unit,
    owner: Option<crate::ids::PlayerId>,
) -> bool {
    Facts::Snapshot(o).territorial_entry(rules, unit, o.unit_movement.get(&id), owner)
}

pub(crate) fn ignores_closed_borders(kind: &str, class: UnitClass) -> bool {
    kind == "rock_band" || class == UnitClass::Religious && kind != "inquisitor"
}

pub(crate) fn unit_ignores_closed_borders(
    rules: &Ruleset,
    game: &Game,
    unit: &Unit,
    class: UnitClass,
) -> bool {
    ignores_closed_borders(&unit.kind, class)
        || unit.kind == "archaeologist"
            && crate::ordinary_content::archaeologist_open_borders(rules, game, unit.owner)
}

fn member_cost(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
    classify_hidden: bool,
) -> Result<(StepCost, bool), String> {
    let unit = game.units.get(id).ok_or("unknown unit")?;
    let profile = cost_profile(rules, game, id).ok_or("unknown movement capabilities")?;
    let (cost, entry) =
        member_cost_for(rules, game, (id, unit, profile), to, classify_hidden, &[])?;
    match entry {
        Entry::Known(landing) if landing.can_stop() => Ok((cost, false)),
        Entry::HiddenBlock => Ok((cost, true)),
        _ => Err("destination is impassable, closed, or occupied".into()),
    }
}

fn member_cost_for(
    rules: &Ruleset,
    game: &Game,
    (id, unit, profile): (UnitId, &Unit, MovementCostProfile),
    to: PlotId,
    classify_hidden: bool,
    participants: &[UnitId],
) -> Result<(StepCost, Entry), String> {
    let definition = rules
        .units
        .get(unit.kind.as_str())
        .ok_or("unknown unit kind")?;
    let adjacent = game.board.distance(unit.plot, to) == Some(1);
    if !adjacent
        && (definition.domain != Domain::Land || !known_tunnel(game, unit.owner, unit.plot, to))
    {
        return Err("destination is not adjacent".into());
    }
    let entry = super::assess_entry_for(rules, game, id, unit, to, classify_hidden, participants);
    if entry == Entry::Known(Landing::Blocked) {
        return Err("destination is impassable, closed, or occupied".into());
    }
    let step = truth_step_terrain(rules, game, unit, to, definition.domain)?;
    // Zone of control affects the actual remainder, never affordability.
    let zone_of_control = profile.affected_by_zone_of_control
        && ZoneOfControlTarget::target(
            definition,
            unit,
            super::is_water(step.to) && !step.deck_edge,
        )
        .is_some_and(|target| truth_zone_of_control(rules, game, unit.owner, to, target, |_| true));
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
        entry,
    ))
}

fn truth_step_terrain<'a>(
    rules: &Ruleset,
    game: &'a Game,
    unit: &Unit,
    to: PlotId,
    domain: Domain,
) -> Result<StepTerrain<'a>, &'static str> {
    let from = game.board.get(unit.plot).ok_or("unknown origin")?;
    let destination = game.board.get(to).ok_or("unknown destination")?;
    Ok(StepTerrain {
        from,
        to: destination,
        river_crossing: game.board.is_river_crossing(unit.plot, to),
        natural_wonder: crate::geography::natural_wonder_at(game, to).map(|(_, kind)| kind),
        embark_facility: embark_facility(game, from) || embark_facility(game, destination),
        deck_edge: domain == Domain::Land
            && !unit.embarked
            && crate::bridges::land_edge(rules, game, unit.plot, to),
        from_deck: domain == Domain::Land
            && !unit.embarked
            && crate::bridges::deck(rules, game, unit.plot),
    })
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
    let domain = if naval_target {
        Domain::Sea
    } else {
        Domain::Land
    };
    observed_zone_of_control_for(
        rules,
        observation,
        geometry,
        to,
        ZoneOfControlTarget::Military(domain),
    )
}

fn observed_zone_of_control_for(
    rules: &Ruleset,
    observation: &Observation,
    geometry: HexGeometry,
    to: PlotId,
    target: ZoneOfControlTarget,
) -> bool {
    fact_zone_of_control(rules, Facts::Snapshot(observation), geometry, to, target)
}

fn fact_zone_of_control(
    rules: &Ruleset,
    facts: Facts<'_>,
    geometry: HexGeometry,
    to: PlotId,
    target: ZoneOfControlTarget,
) -> bool {
    zone_of_control_on_disclosed_edges(rules, facts, geometry, to, target, |from| {
        facts.units_at(rules, from, |occupant| {
            occupant.owner != facts.actor()
                && occupant.hp > 0
                && rules
                    .units
                    .get(occupant.kind)
                    .is_some_and(|definition| facts.projects_zoc(occupant, definition, target))
        })
    })
}

/// Land Zone of Control as seen by the actor considering a Paradrop launch.
pub(crate) fn borrowed_land_zone_of_control(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &crate::model::Player,
    plot: PlotId,
    published: bool,
) -> bool {
    let geometry = game.board.geometry();
    let facts = Facts::Borrowed {
        game,
        actor,
        player,
    };
    let target = ZoneOfControlTarget::Military(Domain::Land);
    if published {
        return fact_zone_of_control(rules, facts, geometry, plot, target);
    }
    // With a directly authored Game, sightings may predate the current board.
    zone_of_control_on_disclosed_edges(rules, facts, geometry, plot, target, |from| {
        game.units.iter().any(|(id, unit)| {
            unit.plot == from
                && unit.owner != actor
                && unit.hp > 0
                && crate::visibility::unit_visible(rules, game, actor, id)
                && rules
                    .units
                    .get(unit.kind.as_str())
                    .is_some_and(|definition| {
                        target.source_projects(
                            definition,
                            unit.promotions.contains("suppression"),
                            unit.embarked,
                            || crate::query::at_war(game, actor, unit.owner),
                            |_| false,
                        )
                    })
        })
    })
}

fn zone_of_control_on_disclosed_edges(
    rules: &Ruleset,
    facts: Facts<'_>,
    geometry: HexGeometry,
    to: PlotId,
    target: ZoneOfControlTarget,
    mut projects_from: impl FnMut(PlotId) -> bool,
) -> bool {
    if facts.tile(to).is_none() {
        return false;
    }
    let mut adjacent = [PlotId(0); 6];
    geometry
        .neighbors_into(to, &mut adjacent)
        .iter()
        .copied()
        .any(|from| {
            facts.visible(from)
                && target.crosses_edge(
                    || facts.river(from, to),
                    || {
                        !(facts.deck(rules, from) || facts.deck(rules, to))
                            || facts.land_edge(rules, from, to)
                    },
                    || facts.naval_edge(from, to),
                )
                && projects_from(from)
        })
}

type OccupantTest<'a, 'f> = dyn FnMut(Occupant<'a>) -> bool + 'f;

pub(crate) fn observed_member_landing<'a>(
    rules: &Ruleset,
    o: &'a Observation,
    id: UnitId,
    unit: &Unit,
    plot: PlotId,
    occupants: impl Iterator<Item = (UnitId, &'a crate::visibility::UnitView)>,
) -> Landing {
    fact_member_landing(rules, Facts::Snapshot(o), id, unit, plot, |test| {
        occupants
            .filter(|(_, view)| view.plot == plot)
            .map(|(id, view)| Occupant::snapshot(id, view))
            .any(test)
    })
}

fn fact_member_landing<'a>(
    rules: &Ruleset,
    facts: Facts<'a>,
    id: UnitId,
    unit: &Unit,
    plot: PlotId,
    occupants: impl FnOnce(&mut OccupantTest<'a, '_>) -> bool,
) -> Landing {
    if !crate::unit_orders::has_route_domain(rules, unit) || facts.cliff(rules, unit, plot) {
        return Landing::Blocked;
    }
    let Some(tile) = facts.tile(plot) else {
        return Landing::Open;
    };
    let Some(def) = rules.units.get(unit.kind.as_str()) else {
        return Landing::Blocked;
    };
    let caps = facts.capabilities(rules, id);
    let deck_edge =
        def.domain == Domain::Land && !unit.embarked && facts.land_edge(rules, unit.plot, plot);
    if facts.protected(tile, plot)
        || def.domain == Domain::Land
            && !unit.embarked
            && !super::is_water(tile)
            && facts.deck(rules, unit.plot)
            && !deck_edge
        || def.domain == Domain::Sea && !facts.naval_edge(unit.plot, plot)
        || !deck_edge
            && caps.as_ref().is_some_and(|caps| {
                !super::terrain_entry_allowed_with_passage(
                    caps,
                    tile,
                    facts.naval_passage(rules, plot),
                )
            })
    {
        return Landing::Blocked;
    }
    if !facts.visible(plot) {
        return Landing::Open;
    }
    if facts
        .wonder(plot)
        .is_some_and(|wonder| !crate::geography::definition(wonder).passable)
        || facts.foreign_city(plot, tile)
        || !facts.territorial_entry(rules, unit, caps.as_ref(), tile.owner)
    {
        return Landing::Blocked;
    }
    let embarked = def.domain == Domain::Land
        && def.class != UnitClass::GiantDeathRobot
        && super::is_water(tile)
        && !deck_edge;
    let mover = super::OccupancyLayer::new(def.domain, def.class, embarked);
    let arriving_on_deck = def.domain == Domain::Land && !embarked;
    let surface = facts.deck(rules, plot).then_some(arriving_on_deck);
    let mut landing = Landing::Open;
    if facts.people_at(plot, |person| {
        landing = landing.combine(person.landing(
            mover,
            def,
            unit.owner,
            surface,
            facts.at_war(person.owner),
        ));
        landing == Landing::Blocked
    }) {
        return Landing::Blocked;
    }
    occupants(&mut |other| {
        if other.id == id
            || surface.is_some_and(|land| {
                land != crate::bridges::deck_unit(rules, other.kind, other.embarked)
            })
        {
            return false;
        }
        let hostile = facts.at_war(other.owner);
        let water = super::is_water(tile);
        let hostile_entry = hostile
            && (!unit.embarked || !water)
            && (tactics::hostile_entry_kind(rules, unit, other.kind)
                || other.grounded_at_airfield
                    && !water
                    && crate::air::blocking_surface_unit(rules, &unit.kind));
        landing = landing.combine(super::occupancy_landing(
            mover,
            super::OccupancyLayer::for_unit(rules, other.kind, other.embarked),
            other.owner == facts.actor(),
            hostile,
            hostile_entry,
            other.kind == "spy",
        ));
        landing == Landing::Blocked
    });
    landing
}

fn observed_step_cost(
    rules: &Ruleset,
    observation: &Observation,
    id: UnitId,
    unit: &Unit,
    to: PlotId,
    adjacent: bool,
    tunnel: impl Fn() -> bool,
) -> Option<StepCost> {
    let profile = *observation.movement_cost_profiles.get(&id)?;
    fact_step_cost(
        rules,
        Facts::Snapshot(observation),
        unit,
        to,
        adjacent,
        tunnel,
        profile,
    )
}

fn observed_step_cost_with_profile(
    rules: &Ruleset,
    observation: &Observation,
    unit: &Unit,
    to: PlotId,
    adjacent: bool,
    tunnel: impl Fn() -> bool,
    profile: MovementCostProfile,
) -> Option<StepCost> {
    fact_step_cost(
        rules,
        Facts::Snapshot(observation),
        unit,
        to,
        adjacent,
        tunnel,
        profile,
    )
}

fn fact_step_cost(
    rules: &Ruleset,
    facts: Facts<'_>,
    unit: &Unit,
    to: PlotId,
    adjacent: bool,
    tunnel: impl Fn() -> bool,
    profile: MovementCostProfile,
) -> Option<StepCost> {
    let tunnel_cost = StepCost {
        price: MovementPoints::from_whole(2),
        strict: true,
        spend_up_to_price: false,
        stop: false,
    };
    if !adjacent && tunnel() {
        return Some(tunnel_cost);
    }
    let step = fact_step_terrain(rules, facts, unit, to, profile)?;
    let ordinary = step_cost(unit, profile, &step, false);
    if ordinary.price > MovementPoints::from_whole(2) && tunnel() {
        Some(tunnel_cost)
    } else {
        Some(ordinary)
    }
}

/// The same adjacent terrain price, using the actor's movement and tile facts.
pub(crate) fn observed_direct_terrain_price(
    rules: &Ruleset,
    observation: &Observation,
    id: UnitId,
    unit: &Unit,
    to: PlotId,
) -> Option<MovementPoints> {
    let geometry = HexGeometry::new(observation.width, observation.height, observation.wrap_x)?;
    if geometry.distance(unit.plot, to) != Some(1)
        || !observation.visible.contains(&to)
        || crate::cliffs::observed_blocked(rules, observation, id, unit, to)
    {
        return None;
    }
    let capabilities = observation.unit_movement.get(&id)?;
    let profile = *observation.movement_cost_profiles.get(&id)?;
    let step = fact_step_terrain(rules, Facts::Snapshot(observation), unit, to, profile)?;
    step.direct_entry_allowed(capabilities)
        .then(|| step_cost(unit, profile, &step, false).price)
}

/// The adjacent terrain price for an owned unit using only the actor's tile facts.
pub(crate) fn borrowed_direct_terrain_price(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: UnitId,
    to: PlotId,
) -> Option<MovementPoints> {
    let facts = Facts::Borrowed {
        game,
        actor,
        player: game.players.get(actor)?,
    };
    let unit = facts.owned_unit(id)?;
    if game.board.distance(unit.plot, to) != Some(1)
        || !facts.visible(to)
        || facts.cliff(rules, unit, to)
    {
        return None;
    }
    let capabilities = super::movement_capabilities(rules, game, id)?;
    let profile = cost_profile(rules, game, id)?;
    let step = fact_step_terrain(rules, facts, unit, to, profile)?;
    step.direct_entry_allowed(&capabilities)
        .then(|| step_cost(unit, profile, &step, false).price)
}

fn fact_step_terrain<'a>(
    rules: &Ruleset,
    facts: Facts<'a>,
    unit: &Unit,
    to: PlotId,
    profile: MovementCostProfile,
) -> Option<StepTerrain<'a>> {
    Some(StepTerrain {
        from: facts.tile(unit.plot)?,
        to: facts.tile(to)?,
        river_crossing: facts.river(unit.plot, to),
        natural_wonder: facts.wonder(to),
        embark_facility: facts.embark_facility(unit.plot) || facts.embark_facility(to),
        deck_edge: !profile.naval && !unit.embarked && facts.land_edge(rules, unit.plot, to),
        from_deck: !profile.naval && !unit.embarked && facts.deck(rules, unit.plot),
    })
}

#[derive(Clone, Copy)]
pub(crate) struct RouteEdge {
    pub to: PlotId,
    pub adjacent: bool,
    pub tunnel: bool,
}

/// Estimate a future move using remembered facts. Actual movement admission and
/// zone-of-control settlement still come from the normal step resolver.
pub(crate) fn observed_route_step(
    rules: &Ruleset,
    observation: &Observation,
    id: UnitId,
    unit: &Unit,
    RouteEdge {
        to,
        adjacent,
        tunnel,
    }: RouteEdge,
) -> Option<(MovementPoints, bool)> {
    let cost = observed_step_cost(rules, observation, id, unit, to, adjacent, || tunnel)?;
    let current_full = unit.movement_start.unwrap_or(MovementPoints::ZERO);
    let future_full = observation
        .owned_unit_stats
        .get(&id)
        .map_or(current_full, |stats| stats.movement.max(current_full));
    if cost.strict && future_full < cost.price {
        return None;
    }
    let embarked = fact_embarked_after(rules, Facts::Snapshot(observation), unit, to)?;
    Some((cost.price, embarked))
}

fn fact_embarked_after(rules: &Ruleset, facts: Facts<'_>, unit: &Unit, to: PlotId) -> Option<bool> {
    let definition = rules.units.get(unit.kind.as_str())?;
    Some(
        definition.domain == crate::rules::Domain::Land
            && definition.class != UnitClass::GiantDeathRobot
            && super::is_water(facts.tile(to)?)
            && (unit.embarked || !facts.land_edge(rules, unit.plot, to)),
    )
}

/// Cost admission uses the current observed terrain and remaining movement.
/// Zones of control can exhaust movement when the engine settles a step.
pub fn observed_affordability(
    rules: &Ruleset,
    observation: &Observation,
    id: UnitId,
    to: PlotId,
) -> Affordability {
    let facts = Facts::Snapshot(observation);
    let Some(unit) = facts.owned_unit(id) else {
        return Affordability::Unaffordable;
    };
    if !crate::unit_orders::has_route_domain(rules, unit) {
        return Affordability::Unaffordable;
    }
    let Some(geometry) = facts.geometry() else {
        return Affordability::Unresolved;
    };
    let escort = facts.escort(id);
    let query = StepQuery {
        rules,
        facts,
        geometry,
        id,
        unit,
        group: escort.ok().flatten(),
    };
    let adjacent = geometry.distance(unit.plot, to) == Some(1);
    let tunnels = fact_tunnel_exits(facts, geometry, unit.plot, rules, id);
    let assessed = query
        .affordability(
            to,
            |id| facts.owned_unit(id),
            adjacent,
            tunnels.contains(&to),
            false,
        )
        .affordability();
    if escort.is_err() {
        assessed.and(Affordability::Unresolved)
    } else {
        assessed
    }
}

#[derive(Clone, Copy)]
struct StepQuery<'a, 'r> {
    rules: &'r Ruleset,
    facts: Facts<'a>,
    geometry: HexGeometry,
    id: UnitId,
    unit: &'a Unit,
    group: Option<tactics::EscortGroup<'a>>,
}

impl<'a> StepQuery<'a, '_> {
    fn members(self) -> impl Iterator<Item = UnitId> {
        self.group
            .into_iter()
            .flat_map(tactics::EscortGroup::members)
            .chain((self.group.is_none()).then_some(self.id))
    }

    fn co_located(self, own_unit: impl Fn(UnitId) -> Option<&'a Unit>) -> bool {
        self.group.is_none_or(|group| {
            group.members().all(|peer| {
                own_unit(peer).map_or(matches!(self.facts, Facts::Snapshot(_)), |unit| {
                    unit.plot == self.unit.plot
                })
            })
        })
    }

    fn assess(
        self,
        to: PlotId,
        own_unit: impl Fn(UnitId) -> Option<&'a Unit>,
        occupants: impl Fn(&mut OccupantTest<'a, '_>) -> bool,
        tunnels: &BTreeSet<PlotId>,
        quote_remaining: bool,
    ) -> StepAssessment {
        if self.unit.movement.is_empty()
            || self.geometry.hex(to).is_none()
            || self.unit.plot == to
            || !self.co_located(&own_unit)
        {
            return StepAssessment::Blocked;
        }
        let adjacent = self.geometry.distance(self.unit.plot, to) == Some(1);
        let tunnel = tunnels.contains(&to);
        if !adjacent && !tunnel {
            return StepAssessment::Blocked;
        }
        let complete = self.members().all(|peer| own_unit(peer).is_some());
        if complete && !self.escort_compatible(&own_unit, |unit| Some(unit.embarked)) {
            return StepAssessment::Blocked;
        }
        if self.members().any(|member| {
            own_unit(member).is_some_and(|unit| {
                unit.movement.is_empty()
                    || !adjacent
                        && !self
                            .rules
                            .units
                            .get(unit.kind.as_str())
                            .is_some_and(|definition| definition.domain == Domain::Land)
                    || !fact_member_landing(self.rules, self.facts, member, unit, to, &occupants)
                        .can_stop()
            })
        }) {
            return StepAssessment::Blocked;
        }
        self.affordability(to, &own_unit, adjacent, tunnel, quote_remaining)
    }

    fn escort_compatible(
        self,
        own_unit: impl Fn(UnitId) -> Option<&'a Unit>,
        embarked_after: impl Fn(&Unit) -> Option<bool>,
    ) -> bool {
        let Some(group) = self.group else {
            return true;
        };
        let at = |id| {
            let unit = own_unit(id)?;
            Some((unit, embarked_after(unit)?))
        };
        let Some((anchor, embarked)) = at(group.anchor) else {
            return false;
        };
        if group.companions.iter().any(|&peer| at(peer).is_none()) {
            return false;
        }
        tactics::compatible_escort_members(
            self.rules,
            anchor,
            embarked,
            group.companions.iter().copied().filter_map(at),
        )
    }

    fn affordability(
        self,
        to: PlotId,
        own_unit: impl Fn(UnitId) -> Option<&'a Unit>,
        adjacent: bool,
        tunnel: bool,
        quote_remaining: bool,
    ) -> StepAssessment {
        if !self.co_located(&own_unit)
            || self.members().any(|id| {
                own_unit(id).is_some_and(|member| {
                    member.movement.is_empty() || self.facts.cliff(self.rules, member, to)
                })
            })
        {
            return StepAssessment::Blocked;
        }
        let current = self.facts.visible(self.unit.plot) && self.facts.visible(to);
        let cost = |member| {
            let unit = own_unit(member)?;
            let tunnel = tunnel
                && self
                    .facts
                    .capabilities(self.rules, member)
                    .is_some_and(|caps| caps.domain == Domain::Land);
            if adjacent && !current || !adjacent && !tunnel {
                return None;
            }
            let profile = self.facts.profile(self.rules, member)?;
            let mut cost = fact_step_cost(
                self.rules,
                self.facts,
                unit,
                to,
                adjacent,
                || tunnel,
                profile,
            )?;
            if quote_remaining && profile.affected_by_zone_of_control {
                cost.stop |= self
                    .facts
                    .tile(to)
                    .and_then(|tile| {
                        let definition = self.rules.units.get(unit.kind.as_str())?;
                        let deck = !profile.naval
                            && !unit.embarked
                            && self.facts.land_edge(self.rules, unit.plot, to);
                        ZoneOfControlTarget::target(
                            definition,
                            unit,
                            super::is_water(tile) && !deck,
                        )
                    })
                    .is_some_and(|target| {
                        fact_zone_of_control(self.rules, self.facts, self.geometry, to, target)
                    });
            }
            Some(cost)
        };
        let complete = self.group.is_none() || self.members().all(|peer| own_unit(peer).is_some());
        let combined = if complete {
            let mut roster = self.members();
            roster.next().and_then(cost).and_then(|first| {
                roster.try_fold(first, |combined, member| {
                    Some(combined.combine(cost(member)?))
                })
            })
        } else {
            cost(self.id)
        };
        if complete
            && self.group.is_some()
            && self.facts.tile(to).is_some()
            && !self.escort_compatible(&own_unit, |peer| {
                fact_embarked_after(self.rules, self.facts, peer, to)
            })
        {
            return StepAssessment::Blocked;
        }
        let delta = current
            .then(|| {
                self.facts.movement_delta(
                    self.unit.owner,
                    self.facts.tile(self.unit.plot)?,
                    self.facts.tile(to)?,
                )
            })
            .flatten();
        let mut result = Affordability::Affordable;
        let mut remaining = None;
        for (id, unit) in self
            .members()
            .filter_map(|id| own_unit(id).map(|unit| (id, unit)))
        {
            let Some(delta) = delta else {
                return StepAssessment::Conditional;
            };
            let full = unit
                .movement_start
                .or_else(|| self.facts.full_movement(self.rules, id));
            let budget = unit.movement.with_whole_bonus(delta);
            result = result.and(member_affordability(
                combined,
                budget,
                full.map(|allowance| allowance.with_whole_bonus(delta)),
            ));
            if id == self.id {
                remaining = combined.map(|cost| cost.remaining(budget));
            }
        }
        match result {
            Affordability::Unaffordable => StepAssessment::Blocked,
            _ if !complete => StepAssessment::Conditional,
            Affordability::Unresolved => StepAssessment::Conditional,
            Affordability::Affordable => remaining
                .map_or(StepAssessment::Conditional, |remaining| {
                    StepAssessment::Known { remaining }
                }),
        }
    }

    fn move_to_suggestions(self) -> Vec<PlotId> {
        let Some(caps) = self.facts.capabilities(self.rules, self.id) else {
            return vec![];
        };
        let origin = self.unit.plot;
        let mut first = [PlotId(0); 6];
        let neighbors = self.geometry.neighbors_into(origin, &mut first);
        neighbors
            .iter()
            .copied()
            .chain(neighbors.iter().flat_map(|&plot| {
                let mut adjacent = [PlotId(0); 6];
                let len = self.geometry.neighbors_into(plot, &mut adjacent).len();
                adjacent.into_iter().take(len)
            }))
            .filter(|&plot| {
                crate::unit_orders::validate_move_to_endpoint(origin, self.geometry, plot, |plot| {
                    self.facts.tile(plot).is_some()
                })
                .is_ok()
                    && self.facts.visible(plot)
                    && self.facts.tile(plot).is_some_and(|tile| {
                        (tile.city.is_none() || tile.owner == Some(self.facts.actor()))
                            && (super::terrain_entry_allowed_with_passage(
                                &caps,
                                tile,
                                caps.domain == Domain::Sea
                                    && self.facts.naval_passage(self.rules, plot),
                            ) || caps.domain == Domain::Land
                                && self.facts.deck(self.rules, plot))
                    })
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StepAssessment {
    Blocked,
    Conditional,
    /// Remaining movement with the disclosed Zone of Control applied.
    Known {
        remaining: MovementPoints,
    },
}

impl StepAssessment {
    fn affordability(self) -> Affordability {
        match self {
            Self::Blocked => Affordability::Unaffordable,
            Self::Conditional => Affordability::Unresolved,
            Self::Known { .. } => Affordability::Affordable,
        }
    }
}

pub(crate) fn observed_navigation<'a, I>(
    rules: &Ruleset,
    observation: &'a Observation,
    (id, unit): (UnitId, &'a Unit),
    own_unit: impl Fn(UnitId) -> Option<&'a Unit>,
    occupants: impl Fn(PlotId) -> I,
) -> (Vec<PlotId>, Vec<PlotId>)
where
    I: Iterator<Item = (UnitId, &'a crate::visibility::UnitView)>,
{
    let facts = Facts::Snapshot(observation);
    let Some(geometry) = facts.geometry() else {
        return (vec![], vec![]);
    };
    // Partial older exports can omit the group or one of its owned members.
    let group = facts.escort(id).ok().flatten();
    snapshot_navigation(
        StepQuery {
            rules,
            facts,
            geometry,
            id,
            unit,
            group,
        },
        own_unit,
        occupants,
    )
}

fn snapshot_navigation<'a, I>(
    query: StepQuery<'a, '_>,
    own_unit: impl Fn(UnitId) -> Option<&'a Unit>,
    occupants: impl Fn(PlotId) -> I,
) -> (Vec<PlotId>, Vec<PlotId>)
where
    I: Iterator<Item = (UnitId, &'a crate::visibility::UnitView)>,
{
    if !query.co_located(&own_unit) {
        return (vec![], vec![]);
    }
    let suggestions = query.move_to_suggestions();
    if query.unit.movement.is_empty() {
        return (vec![], suggestions);
    }
    let tunnels = fact_tunnel_exits(
        query.facts,
        query.geometry,
        query.unit.plot,
        query.rules,
        query.id,
    );
    let adjacent = query.geometry.neighbors(query.unit.plot);
    let destinations = adjacent
        .iter()
        .copied()
        .chain(tunnels.iter().copied().filter(|to| !adjacent.contains(to)))
        .filter(|&to| {
            query.assess(
                to,
                &own_unit,
                |test| {
                    occupants(to)
                        .map(|(id, view)| Occupant::snapshot(id, view))
                        .any(test)
                },
                &tunnels,
                false,
            ) != StepAssessment::Blocked
        })
        .collect();
    (destinations, suggestions)
}

fn observed_movement_delta(
    observation: &Observation,
    owner: crate::ids::PlayerId,
    from: &Plot,
    to: &Plot,
) -> Option<i32> {
    let congress = observation.domains.congress.as_ref()?;
    let bonus = |plot: &Plot| {
        congress
            .emergencies
            .iter()
            .filter(|c| {
                c.started
                    && !c.resolved
                    && c.deadline > observation.turn
                    && c.members.contains(&owner)
                    && c.kind.aggressor() == plot.owner
            })
            .map(|c| {
                c.kind
                    .armed()
                    .map_or(0, crate::congress::ArmedKind::active_movement)
            })
            .sum::<i32>()
    };
    Some(bonus(to) - bonus(from))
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
fn fact_tunnel_exits(
    facts: Facts<'_>,
    geometry: HexGeometry,
    origin: PlotId,
    rules: &Ruleset,
    id: UnitId,
) -> BTreeSet<PlotId> {
    let mut adjacent = [PlotId(0); 6];
    if !geometry
        .neighbors_into(origin, &mut adjacent)
        .iter()
        .any(|&plot| facts.tile(plot).is_some_and(crate::movement::tunnel_portal))
        || !facts
            .capabilities(rules, id)
            .is_some_and(|caps| caps.domain == Domain::Land)
        || !facts.tile(origin).is_some_and(|tile| {
            !super::is_water(tile) && tile.terrain != crate::model::Terrain::Mountain
        })
    {
        return BTreeSet::new();
    }
    crate::movement::tunnel_exits(geometry, origin, |id| facts.tile(id))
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
        HexGeometry::new(observation.width, observation.height, observation.wrap_x)
    else {
        return vec![];
    };
    observed_destinations_for(observation, id, unit.plot, geometry)
}

pub(crate) fn observed_destinations_for(
    observation: &Observation,
    id: UnitId,
    origin: PlotId,
    geometry: HexGeometry,
) -> Vec<PlotId> {
    let mut destinations = geometry.neighbors(origin);
    let caps = observation.unit_movement.get(&id);
    if caps.is_some_and(|caps| caps.domain == Domain::Land)
        && observation
            .known_tiles
            .get(&origin)
            .is_some_and(|p| !super::is_water(p) && p.terrain != crate::model::Terrain::Mountain)
    {
        for exit in
            crate::movement::tunnel_exits(geometry, origin, |id| observation.known_tiles.get(&id))
        {
            if !destinations.contains(&exit) {
                destinations.push(exit);
            }
        }
    }
    destinations
}
