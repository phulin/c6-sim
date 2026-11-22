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
    let exempt = rules
        .units
        .get(unit.kind.as_str())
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
    observation.known_tiles.contains_key(&to)
        && observation.units.iter().any(|(id, view)| {
            view.owner != observation.player_id
                && view.hp > 0
                && observation.visible.contains(&view.plot)
                && geometry.distance(view.plot, to) == Some(1)
                && rules.units.get(&view.kind).is_some_and(|definition| {
                    let fact = observation.zone_of_control_facts.get(id);
                    target.source_projects(
                        definition,
                        fact == Some(&ZoneOfControlFact::Suppression),
                        view.embarked,
                        || {
                            observation
                                .known_players
                                .get(&view.owner)
                                .is_some_and(|player| player.at_war)
                        },
                        |religion| matches!(fact, Some(ZoneOfControlFact::OpposesReligions(opposed)) if opposed.contains(&religion)),
                    )
                })
                && target.crosses_edge(
                    || {
                        observation
                            .known_river_edges
                            .contains(&(view.plot.min(to), view.plot.max(to)))
                    },
                    || {
                        !(crate::bridges::observed_deck(rules, observation, view.plot)
                            || crate::bridges::observed_deck(rules, observation, to))
                            || crate::bridges::observed_land_edge(rules, observation, view.plot, to)
                    },
                    || crate::canals::observed_naval_edge(observation, view.plot, to),
                )
        })
}

/// Missing destination facts keep the order conditional. Each member of an
/// escort formation must pass the same observed terrain and stacking checks.
pub(crate) fn observed_member_can_enter<'a>(
    rules: &Ruleset,
    o: &Observation,
    id: UnitId,
    unit: &Unit,
    plot: PlotId,
    occupants: impl Iterator<Item = (UnitId, &'a crate::visibility::UnitView)>,
) -> bool {
    observed_member_landing(rules, o, id, unit, plot, occupants).can_stop()
}

pub(crate) fn observed_member_landing<'a>(
    rules: &Ruleset,
    o: &Observation,
    id: UnitId,
    unit: &Unit,
    plot: PlotId,
    occupants: impl Iterator<Item = (UnitId, &'a crate::visibility::UnitView)>,
) -> Landing {
    if !crate::unit_orders::has_route_domain(rules, unit)
        || crate::cliffs::observed_blocked(rules, o, id, unit, plot)
    {
        return Landing::Blocked;
    }
    let Some(tile) = o.known_tiles.get(&plot) else {
        return Landing::Open;
    };
    if crate::fortifications::observed_protects(o, tile.owner.unwrap_or(unit.owner), plot)
        && tile.owner.is_some_and(|owner| owner != unit.owner)
    {
        return Landing::Blocked;
    }
    if crate::bridges::deck_unit(rules, &unit.kind, unit.embarked)
        && !crate::query::is_water(tile)
        && crate::bridges::observed_deck(rules, o, unit.plot)
        && !crate::bridges::observed_land_edge(rules, o, unit.plot, plot)
    {
        return Landing::Blocked;
    }
    if o.unit_movement.get(&id).is_some_and(|caps| {
        caps.domain == crate::rules::Domain::Sea
            && !crate::canals::observed_naval_edge(o, unit.plot, plot)
    }) {
        return Landing::Blocked;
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
        return Landing::Blocked;
    }
    if !o.visible.contains(&plot) {
        return Landing::Open;
    }
    let Some(def) = rules.units.get(unit.kind.as_str()) else {
        return Landing::Open;
    };
    if o.geography
        .wonders
        .values()
        .any(|w| w.tiles.contains(&plot) && !crate::geography::definition(w.kind).passable)
        || o.cities
            .iter()
            .any(|(_, city)| city.plot == plot && city.owner != o.player_id)
        || !observed_territorial_entry_allowed(rules, o, id, unit, tile.owner)
    {
        return Landing::Blocked;
    }
    let mut occupants = occupants
        .filter(|&(other, v)| other != id && v.plot == plot)
        .peekable();
    let mut people = o
        .great_person_occupants
        .iter()
        .filter(|p| p.plot == plot)
        .peekable();
    if occupants.peek().is_none() && people.peek().is_none() {
        return Landing::Open;
    }
    let embarked = observed_embarked_after(rules, o, unit, plot).unwrap_or(false);
    let mover = super::OccupancyLayer::new(def.domain, def.class, embarked);
    let bridge_deck = crate::bridges::observed_deck(rules, o, plot);
    let arriving_on_deck = def.domain == Domain::Land && !embarked;
    let mut landing = Landing::Open;
    let surface = bridge_deck.then_some(arriving_on_deck);
    for person in people {
        let hostile = o
            .known_players
            .get(&person.owner)
            .is_some_and(|player| player.at_war);
        landing = landing.combine(person.landing(mover, def, unit.owner, surface, hostile));
        if landing == Landing::Blocked {
            return landing;
        }
    }
    for (_, view) in occupants {
        if bridge_deck
            && arriving_on_deck != crate::bridges::deck_unit(rules, &view.kind, view.embarked)
        {
            continue;
        }
        let hostile = o
            .known_players
            .get(&view.owner)
            .is_some_and(|player| player.at_war);
        landing = landing.combine(super::occupancy_landing(
            mover,
            super::OccupancyLayer::for_unit(rules, &view.kind, view.embarked),
            view.owner == o.player_id,
            hostile,
            hostile && crate::tactics::observed_hostile_entry_for(rules, o, id, unit, view),
            view.kind == "spy",
        ));
        if landing == Landing::Blocked {
            break;
        }
    }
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
    observed_step_cost_with_profile(rules, observation, unit, to, adjacent, tunnel, profile)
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
    let tunnel_cost = StepCost {
        price: MovementPoints::from_whole(2),
        strict: true,
        spend_up_to_price: false,
        stop: false,
    };
    if !adjacent && tunnel() {
        return Some(tunnel_cost);
    }
    let step = observed_step_terrain(rules, observation, unit, to, profile)?;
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
    let step = observed_step_terrain(rules, observation, unit, to, profile)?;
    step.direct_entry_allowed(capabilities)
        .then(|| step_cost(unit, profile, &step, false).price)
}

fn observed_step_terrain<'a>(
    rules: &Ruleset,
    observation: &'a Observation,
    unit: &Unit,
    to: PlotId,
    profile: MovementCostProfile,
) -> Option<StepTerrain<'a>> {
    Some(StepTerrain {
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
    let embarked = observed_embarked_after(rules, observation, unit, to)?;
    Some((cost.price, embarked))
}

fn observed_embarked_after(
    rules: &Ruleset,
    observation: &Observation,
    unit: &Unit,
    to: PlotId,
) -> Option<bool> {
    let definition = rules.units.get(unit.kind.as_str())?;
    Some(
        definition.domain == crate::rules::Domain::Land
            && definition.class != UnitClass::GiantDeathRobot
            && super::is_water(observation.known_tiles.get(&to)?)
            && (unit.embarked
                || !crate::bridges::observed_land_edge(rules, observation, unit.plot, to)),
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
    let own_unit = |id| {
        observation
            .units
            .iter()
            .find(|(candidate, _)| *candidate == id)
            .and_then(|(_, view)| view.owned.as_deref())
            .filter(|unit| unit.owner == observation.player_id)
    };
    let Some(unit) = own_unit(id) else {
        return Affordability::Unaffordable;
    };
    let Some(geometry) =
        HexGeometry::new(observation.width, observation.height, observation.wrap_x)
    else {
        return Affordability::Unresolved;
    };
    observed_affordability_for(rules, observation, (id, unit), to, geometry, own_unit)
}

pub(crate) fn observed_affordability_for<'a>(
    rules: &Ruleset,
    observation: &Observation,
    (id, unit): (UnitId, &Unit),
    to: PlotId,
    geometry: HexGeometry,
    own_unit: impl Fn(UnitId) -> Option<&'a Unit>,
) -> Affordability {
    if !crate::unit_orders::has_route_domain(rules, unit) {
        return Affordability::Unaffordable;
    }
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
        if !known_jump {
            current_tile(unit.plot)?;
            current_tile(to)?;
        }
        observed_step_cost(rules, observation, id, unit, to, adjacent, || {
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
    let affordability = |cost, id, unit: &Unit| {
        if unit.movement.is_empty() {
            return Affordability::Unaffordable;
        }
        let Some(delta) =
            current_tile(unit.plot)
                .zip(current_tile(to))
                .and_then(|(from, destination)| {
                    observed_movement_delta(observation, unit.owner, from, destination)
                })
        else {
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
    let group = match crate::tactics::escort_group_from(&tactics.units, id) {
        Ok(Some(group)) => group,
        Ok(None) => return own_affordability,
        Err(_) => return own_affordability.and(Affordability::Unresolved),
    };
    let mut combined = own;
    let mut members = Vec::with_capacity(group.companions.len() + 1);
    for member in group.members() {
        let Some(peer) = own_unit(member) else {
            return own_affordability.and(Affordability::Unresolved);
        };
        if peer.plot != unit.plot
            || crate::cliffs::observed_blocked(rules, observation, member, peer, to)
            || peer.movement.is_empty()
            || geometry.distance(peer.plot, to) != Some(1)
                && !observed_tunnel(observation, peer.plot, to)
        {
            return Affordability::Unaffordable;
        }
        if member != id {
            combined = combined
                .zip(cost(member, peer))
                .map(|(old, next)| old.combine(next));
        }
        members.push((member, peer));
    }
    let future = |(_, peer)| {
        observed_embarked_after(rules, observation, peer, to).map(|embarked| (peer, embarked))
    };
    let future_members: Option<Vec<_>> = members.iter().copied().map(future).collect();
    let landing = match future_members {
        Some(future)
            if !crate::tactics::compatible_escort_members(
                rules,
                future[0].0,
                future[0].1,
                future[1..].iter().copied(),
            ) =>
        {
            Affordability::Unaffordable
        }
        Some(_) => Affordability::Affordable,
        None => Affordability::Unresolved,
    };
    members
        .into_iter()
        .fold(own_affordability.and(landing), |result, (member, peer)| {
            result.and(affordability(combined, member, peer))
        })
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
    if observation
        .unit_movement
        .get(&id)
        .is_some_and(|caps| caps.domain == Domain::Land)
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
