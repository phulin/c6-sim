//! Movement costs from owned unit abilities and the facts of a single step.
use super::{Entry, Landing};
use crate::{
    MovementPoints, RouteTier,
    content::STOCK_RULESET_ID,
    geography::NaturalWonder,
    hex::HexGeometry,
    ids::{PlayerId, PlotId, ReligionId, UnitId},
    model::{Feature, Game, Plot, Terrain, Unit},
    rules::{Domain, Ruleset, UnitClass, UnitDef},
    tactics,
};
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;

pub(crate) mod observed;
pub(crate) use observed::Navigation;
use observed::{Facts, Occupant};
mod transit;
pub(crate) use transit::{
    PreparedTransit, TransitBudget, TransitWaypoint, prepare_transit, route_transit_budget,
    route_transit_edge,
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
            let ignores_shore_surcharge = rules.id == STOCK_RULESET_ID && unit.kind == "redcoat";
            Some(if ignores_shore_surcharge {
                MovementPoints::ONE
            } else {
                MovementPoints::ZERO
            })
        } else {
            transition_cost
        },
        land_transition: definition.domain == Domain::Land,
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
    bridge: crate::bridges::Step,
}

impl StepTerrain<'_> {
    fn direct_entry_allowed(
        &self,
        capabilities: &super::MovementCapabilities,
        unit: &Unit,
    ) -> bool {
        self.natural_wonder
            .is_none_or(|wonder| crate::geography::definition(wonder).passable)
            && super::step_terrain_entry_allowed(
                capabilities,
                self.to,
                false,
                self.bridge,
                unit.embarked,
            )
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

/// The bridge's route is usable by Land units approaching or departing on land.
pub(crate) fn golden_gate_route_cost(
    from: &Plot,
    to: &Plot,
    bridge: crate::bridges::Step,
) -> Option<MovementPoints> {
    if super::is_water(from) && !bridge.stock_source()
        || super::is_water(to) && !bridge.stock_destination()
    {
        return None;
    }
    from.operational_route()
        .edge_cost(to.operational_route(), false)
}

#[derive(Clone, Copy)]
pub(crate) struct StepCost {
    price: MovementPoints,
    stock_price: Option<StockEdgePrice>,
    adjacent_tunnel_operational: Option<bool>,
    spend_up_to_price: bool,
    stop: bool,
    strict: bool,
}

impl StepCost {
    pub(crate) fn combine(self, peer: Self) -> Self {
        let stock_price = self
            .stock_price
            .zip(peer.stock_price)
            .map(|(own, peer)| own.combine(peer));
        Self {
            price: stock_price.map_or_else(|| self.price.max(peer.price), StockEdgePrice::price),
            stock_price,
            adjacent_tunnel_operational: self
                .adjacent_tunnel_operational
                .zip(peer.adjacent_tunnel_operational)
                .map(|(own, peer)| own && peer),
            spend_up_to_price: self.spend_up_to_price && peer.spend_up_to_price,
            stop: self.stop || peer.stop,
            strict: self.strict || peer.strict,
        }
    }

    fn tunnel(stop: bool) -> Self {
        Self {
            price: MovementPoints::from_whole(2),
            stock_price: None,
            adjacent_tunnel_operational: None,
            strict: true,
            spend_up_to_price: false,
            stop,
        }
    }

    fn with_tunnel(self) -> Option<Self> {
        if self.price <= MovementPoints::from_whole(2) {
            return Some(self);
        }
        self.adjacent_tunnel_operational
            .map_or(Some(self), |open| open.then(|| Self::tunnel(self.stop)))
    }

    fn remaining(self, budget: MovementPoints) -> MovementPoints {
        if self.stop {
            MovementPoints::ZERO
        } else {
            budget.spend(self.price)
        }
    }

    fn remaining_after_cap(
        self,
        budget: MovementPoints,
        cap: Option<MovementPoints>,
    ) -> MovementPoints {
        self.remaining(budget.min(cap.unwrap_or(budget)))
    }
}

#[derive(Clone, Copy)]
enum StepPricing {
    Individual,
    RedcoatShore,
    StockFormation { escort_mobility: bool },
}

impl StepPricing {
    fn for_unit(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> Self {
        if rules.id != STOCK_RULESET_ID {
            return Self::Individual;
        }
        if tactics::is_escorted(game, id) {
            Self::StockFormation {
                escort_mobility: tactics::grants_escort_movement(rules, game, id),
            }
        } else {
            Self::for_individual(rules, unit)
        }
    }

    fn for_individual(rules: &Ruleset, unit: &Unit) -> Self {
        if rules.id == STOCK_RULESET_ID && unit.kind == "redcoat" {
            Self::RedcoatShore
        } else {
            Self::Individual
        }
    }
}

#[derive(Clone, Copy)]
struct StockEdgePrice {
    // Terrain, feature, river, shore. Each phase has a separate ignore rule.
    surcharges: [i32; 4],
    ignored: u8,
    ignored_by_mobility: u8,
}

impl StockEdgePrice {
    fn new(
        unit: &Unit,
        profile: MovementCostProfile,
        step: &StepTerrain<'_>,
        river: bool,
        shore_discount: Option<bool>,
        escort_mobility: bool,
    ) -> Self {
        let tile = step.to;
        let ignores_all_terrain = profile.ignores_terrain || unit.kind == "helicopter";
        let ignores_hills = profile.ignores_hills
            || matches!(unit.kind.as_str(), "oromo_cavalry" | "khevsur")
            || unit.promotions.contains("alpine");
        let ignores_woods =
            wooded(tile) && (unit.kind == "ngao_mbeba" || unit.promotions.contains("ranger"));
        let ignores_river = unit.promotions.contains("amphibious");
        let ignores_shores = shore_discount.unwrap_or(false);
        let ignored = [ignores_hills, ignores_woods, ignores_river, ignores_shores]
            .into_iter()
            .enumerate()
            .fold(0, |mask, (phase, ignore)| {
                mask | (u8::from(ignore || (phase < 3 && ignores_all_terrain)) << phase)
            });
        let feature = wooded(tile)
            || tile
                .feature
                .is_some_and(|feature| feature == Feature::Marsh || feature.is_fire_affected());
        Self {
            surcharges: [
                i32::from(tile.hills),
                wonder_surcharge(step.natural_wonder) + i32::from(feature),
                2 * i32::from(river),
                2 * i32::from(shore_discount.is_some()),
            ],
            ignored,
            ignored_by_mobility: if escort_mobility { ignored } else { 0 },
        }
    }

    fn combine(self, other: Self) -> Self {
        Self {
            surcharges: self.surcharges,
            ignored: self.ignored & other.ignored,
            ignored_by_mobility: self.ignored_by_mobility | other.ignored_by_mobility,
        }
    }

    fn price(self) -> MovementPoints {
        let ignored = self.ignored | self.ignored_by_mobility;
        let surcharges: i32 = self
            .surcharges
            .into_iter()
            .enumerate()
            .filter_map(|(phase, price)| (ignored & (1 << phase) == 0).then_some(price))
            .sum();
        MovementPoints::from_whole(1 + surcharges)
    }
}

fn step_cost(
    unit: &Unit,
    profile: MovementCostProfile,
    step: &StepTerrain<'_>,
    pricing: StepPricing,
    zone_of_control: bool,
) -> StepCost {
    let (from_water, to_water) = step.bridge.cliff_surfaces(
        unit.embarked,
        super::is_water(step.from),
        super::is_water(step.to),
    );
    let stock_bridge = step.bridge.stock();
    let transition = profile.land_transition && !stock_bridge && from_water != to_water;
    let stock_formation = matches!(pricing, StepPricing::StockFormation { .. });
    let river = step.river_crossing
        && !stock_bridge
        && (!stock_formation
            || !from_water && !to_water && step.from.city.is_none() && step.to.city.is_none());
    let mut stock_price = None;
    let price = if profile.naval {
        MovementPoints::ONE
    } else if step.bridge.directional_connection(unit.embarked) {
        let route = |p: &Plot| {
            if super::is_water(p) {
                crate::RouteTier::Modern
            } else {
                p.operational_route()
            }
        };
        route(step.from)
            .edge_cost(route(step.to), river)
            .unwrap_or(MovementPoints::ONE)
    } else if transition {
        let directional_cost = if to_water {
            profile.embark_cost
        } else {
            profile.disembark_cost
        };
        let shore_discount = Some(
            step.embark_facility
                || directional_cost.is_some_and(|cost| cost <= MovementPoints::ONE),
        );
        match pricing {
            StepPricing::StockFormation { escort_mobility } => {
                let phases = StockEdgePrice::new(
                    unit,
                    profile,
                    step,
                    false,
                    shore_discount,
                    escort_mobility,
                );
                stock_price = Some(phases);
                phases.price()
            }
            StepPricing::RedcoatShore
                if !to_water && directional_cost == Some(MovementPoints::ONE) =>
            {
                StockEdgePrice::new(unit, profile, step, false, shore_discount, false).price()
            }
            _ => directional_cost.unwrap_or_else(|| {
                MovementPoints::from_whole(if step.embark_facility { 1 } else { 3 })
            }),
        }
    } else if !stock_bridge && (from_water || to_water) {
        MovementPoints::ONE
    } else if let Some(cost) = if stock_bridge {
        golden_gate_route_cost(step.from, step.to, step.bridge)
    } else {
        route_edge_cost(step.from, step.to, river)
    } {
        cost
    } else if let StepPricing::StockFormation { escort_mobility } = pricing {
        let phases = StockEdgePrice::new(unit, profile, step, river, None, escort_mobility);
        stock_price = Some(phases);
        phases.price()
    } else if profile.ignores_terrain
        || unique_terrain_discount(unit, step.to)
        || promotion_terrain_discount(unit, step.to)
    {
        MovementPoints::ONE
    } else {
        let base = if river { 3 } else { 1 };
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
        stock_price,
        adjacent_tunnel_operational: None,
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
    cost.with_tunnel()
        .map(|cost| cost.price)
        .ok_or_else(|| "known tunnel route is obstructed".into())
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
    step.direct_entry_allowed(&capabilities, unit).then(|| {
        step_cost(
            unit,
            profile,
            &step,
            StepPricing::for_individual(rules, unit),
            false,
        )
        .price
    })
}

/// Zone of Control when a surviving stock theological attacker pays movement.
pub(crate) fn theological_zone_of_control(
    rules: &Ruleset,
    game: &Game,
    attacker: UnitId,
    to: PlotId,
) -> bool {
    let Some(unit) = game.units.get(attacker) else {
        return false;
    };
    let Some(definition) = rules.units.get(unit.kind.as_str()) else {
        return false;
    };
    let Some(faith) = unit.religion else {
        return false;
    };
    let domain = if unit.embarked {
        Domain::Sea
    } else {
        definition.domain
    };
    let layer = super::OccupancyLayer::for_definition(&unit.kind, definition, unit.embarked);
    let mut buffer = [PlotId(0); 6];
    let adjacent = game.board.neighbors_into(to, &mut buffer);
    adjacent
        .iter()
        .any(|&plot| enemy_defensible_district(rules, game, unit.owner, plot))
        || game.units.iter().any(|(id, other)| {
            adjacent.contains(&other.plot)
                && other.owner != unit.owner
                && other.hp > 0
                && religious_hostility(other.religion, faith)
                && rules.units.get(other.kind.as_str()).is_some_and(|source| {
                    source.domain == domain
                        && super::OccupancyLayer::for_definition(
                            &other.kind,
                            source,
                            other.embarked,
                        ) == layer
                })
                && (!game.board.is_river_crossing(other.plot, to)
                    || game
                        .board
                        .get(other.plot)
                        .is_some_and(|plot| plot.city.is_some()))
                && crate::visibility::unit_visible(rules, game, unit.owner, id)
        })
}

pub(crate) fn enemy_defensible_district(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
) -> bool {
    game.board.get(plot).is_some_and(|tile| {
        tile.owner
            .is_some_and(|owner| super::at_war(game, actor, owner))
            && (tile.city.is_some()
                || tile
                    .district
                    .and_then(|id| game.districts.get(id))
                    .is_some_and(|district| {
                        crate::production::district_operational(district)
                            && rules
                                .districts
                                .get(district.kind.as_str())
                                .is_some_and(|def| def.defensible)
                    }))
    })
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
    if super::remaining_movement(rules, game, id).is_empty() {
        return Err("unit has no movement".into());
    }
    let stock_formation = group.is_some() && rules.id == STOCK_RULESET_ID;
    let observed_tunnel = known_tunnel(rules, game, unit.owner, unit.plot, to);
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
                || !known_tunnel(rules, game, unit.owner, participant.plot, to)
            {
                return Err("tunnel traversal requires a land unit and a known exit".into());
            }
        }
    }
    if !visible {
        for member in tactics::movement_participants(game, id) {
            let member_unit = game.units.get(member).ok_or("missing escort")?;
            if !stock_formation && member_unit.movement.is_empty()
                || game.board.distance(member_unit.plot, to) != Some(1)
                    && !known_tunnel(rules, game, unit.owner, member_unit.plot, to)
            {
                return Err("movement participant cannot reach destination".into());
            }
            if crate::cliffs::known_blocked(rules, game, member, to) {
                return Err("known cliff blocks movement".into());
            }
            if let Some(tile) = player.known_plots.get(&to) {
                let capabilities = super::movement_capabilities(rules, game, member)
                    .ok_or("unknown movement capabilities")?;
                if !super::step_terrain_entry_allowed(
                    &capabilities,
                    tile,
                    tile.district.is_some()
                        || tile
                            .wonder
                            .as_ref()
                            .is_some_and(|k| crate::canals::is_panama(rules, k)),
                    crate::bridges::known_step(rules, game, unit.owner, member_unit.plot, to),
                    member_unit.embarked,
                ) {
                    return Err("known terrain is impassable".into());
                }
            }
        }
    }
    match resolve_step(rules, game, id, to, visible, group) {
        Ok(plan) => Ok(plan),
        Err(_) if !visible || observed_tunnel && !truth_tunnel(rules, game, unit.plot, to) => {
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
    let cost = cost
        .with_tunnel()
        .ok_or("known tunnel route is obstructed")?;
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
    let stock_group = group.filter(|_| rules.id == STOCK_RULESET_ID);
    if let Some(group) = stock_group {
        let lead = game.units.get(id).unwrap();
        let delta = emergency_movement_delta(game, lead, to);
        let budget = formation_movement(rules, game, group, delta, |member| {
            game.units.get(member).unwrap()
        });
        if formation_affordability(Some(cost), budget, group.has_moved(rules, game))
            != Affordability::Affordable
        {
            return Err("insufficient movement for terrain".into());
        }
    }
    let step = |id| {
        let unit = game.units.get(id).ok_or("missing movement participant")?;
        if stock_group.is_some() {
            Ok(charged_step(rules, game, id, unit, to, cost))
        } else {
            member_step(rules, game, id, unit, to, cost)
        }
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
    let delta = emergency_movement_delta(game, unit, to);
    let budget = unit.movement.with_whole_bonus(delta);
    let allowance =
        movement_start(rules, game, id, unit).map(|allowance| allowance.with_whole_bonus(delta));
    if personal_step_affordability(rules, game, id, Some(cost), budget, allowance)
        != Affordability::Affordable
    {
        return Err("insufficient movement for terrain");
    }
    Ok(MemberStep {
        id,
        remaining: cost.remaining(budget),
        allowance,
        embarked: crate::bridges::embarked_after(rules, game, unit, to),
    })
}

fn emergency_movement_delta(game: &Game, unit: &Unit, to: PlotId) -> i32 {
    crate::congress::emergency_movement_bonus(game, unit.owner, to)
        - crate::congress::emergency_movement_bonus(game, unit.owner, unit.plot)
}

fn movement_start(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> Option<MovementPoints> {
    unit.movement_start.or_else(|| {
        if rules.id == STOCK_RULESET_ID {
            super::unescorted_unit_stats(rules, game, id)
        } else {
            super::unit_stats(rules, game, id)
        }
        .map(|stats| stats.movement)
    })
}

fn charged_step(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    to: PlotId,
    cost: StepCost,
) -> MemberStep {
    let delta = emergency_movement_delta(game, unit, to);
    let embarked = crate::bridges::embarked_after(rules, game, unit, to);
    let cap = truth_formation_transition_cap(rules, game, id, unit, to, embarked);
    MemberStep {
        id,
        remaining: cost.remaining_after_cap(unit.movement.with_whole_bonus(delta), cap),
        allowance: movement_start(rules, game, id, unit)
            .map(|allowance| allowance.with_whole_bonus(delta)),
        embarked,
    }
}

fn formation_transition_cap(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    destination: (PlotId, &Plot, i32),
    embarked: bool,
) -> Option<MovementPoints> {
    if unit.embarked == embarked {
        return None;
    }
    super::personal_movement_on_surface(rules, game, id, unit, destination, embarked)
}

fn truth_formation_transition_cap(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    to: PlotId,
    embarked: bool,
) -> Option<MovementPoints> {
    formation_transition_cap(
        rules,
        game,
        id,
        unit,
        (
            to,
            game.board.get(to)?,
            crate::congress::emergency_movement_bonus(game, unit.owner, to),
        ),
        embarked,
    )
}

fn fact_formation_transition_cap(
    rules: &Ruleset,
    facts: Facts<'_>,
    id: UnitId,
    unit: &Unit,
    to: PlotId,
    embarked: bool,
) -> Option<MovementPoints> {
    let tile = facts.tile(to)?;
    formation_transition_cap(
        rules,
        facts.game,
        id,
        unit,
        (to, tile, facts.movement_bonus(unit.owner, tile)),
        embarked,
    )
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
    let step = member_step(rules, game, id, unit, to, cost.with_tunnel()?).ok()?;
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
        && (definition.domain != Domain::Land
            || !known_tunnel(rules, game, unit.owner, unit.plot, to))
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
            super::is_water(step.to)
                && (definition.domain != Domain::Land
                    || step.bridge.land_arrives_embarked(unit.embarked, true)),
        )
        .is_some_and(|target| truth_zone_of_control(rules, game, unit.owner, to, target, |_| true));
    Ok((
        {
            let pricing = StepPricing::for_unit(rules, game, id, unit);
            let mut ordinary = step_cost(unit, profile, &step, pricing, zone_of_control);
            let formation = matches!(pricing, StepPricing::StockFormation { .. });
            let knows_tunnel = definition.domain == Domain::Land
                && (!adjacent || formation || ordinary.price > MovementPoints::from_whole(2))
                && known_tunnel(rules, game, unit.owner, unit.plot, to);
            if adjacent && formation {
                ordinary.adjacent_tunnel_operational =
                    knows_tunnel.then(|| truth_tunnel(rules, game, unit.plot, to));
                ordinary
            } else if (!adjacent || ordinary.price > MovementPoints::from_whole(2)) && knows_tunnel
            {
                if !truth_tunnel(rules, game, unit.plot, to) {
                    return Err("known tunnel route is obstructed".into());
                }
                StepCost::tunnel(ordinary.stop)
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
        bridge: if domain == Domain::Land {
            crate::bridges::step(rules, game, unit.plot, to)
        } else {
            crate::bridges::Step::default()
        },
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

fn personal_step_affordability(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    cost: Option<StepCost>,
    remaining: MovementPoints,
    allowance: Option<MovementPoints>,
) -> Affordability {
    if rules.id == STOCK_RULESET_ID && tactics::escort_movement_marked(game, id) {
        formation_affordability(cost, remaining, true)
    } else {
        member_affordability(cost, remaining, allowance)
    }
}

fn formation_movement<'a>(
    rules: &Ruleset,
    game: &Game,
    group: tactics::EscortGroup<'_>,
    delta: i32,
    member: impl Fn(UnitId) -> &'a Unit,
) -> MovementPoints {
    group.movement_allowance(rules, game, |id| {
        let unit = member(id);
        super::effective_personal_movement(game, id, unit, unit.movement.with_whole_bonus(delta))
    })
}

fn formation_affordability(
    cost: Option<StepCost>,
    remaining: MovementPoints,
    has_moved: bool,
) -> Affordability {
    if has_moved && cost.is_some_and(|cost| cost.price > remaining) {
        return Affordability::Unaffordable;
    }
    member_affordability(cost, remaining, Some(remaining))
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

fn fact_zone_of_control(
    rules: &Ruleset,
    facts: Facts<'_>,
    geometry: HexGeometry,
    to: PlotId,
    target: ZoneOfControlTarget,
    published: bool,
) -> bool {
    zone_of_control_on_disclosed_edges(rules, facts, geometry, to, target, |from| {
        facts.units_at_with_publication(rules, from, published, |occupant| {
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
    let facts = Facts {
        game,
        actor,
        player,
    };
    let target = ZoneOfControlTarget::Military(Domain::Land);
    if published {
        return fact_zone_of_control(rules, facts, geometry, plot, target, true);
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

pub(crate) fn fact_member_landing<'a>(
    rules: &Ruleset,
    facts: Facts<'a>,
    id: UnitId,
    unit: &Unit,
    plot: PlotId,
    published: bool,
    occupants: impl FnOnce(&mut OccupantTest<'a, '_>) -> bool,
) -> Landing {
    let Some(def) = crate::unit_orders::route_definition(rules, unit) else {
        return Landing::Blocked;
    };
    if facts.cliff(rules, unit, plot) {
        return Landing::Blocked;
    }
    let Some(tile) = facts.tile(plot) else {
        return Landing::Open;
    };
    let water = super::is_water(tile);
    let bridge = facts.bridge_step(rules, unit.plot, plot);
    // Ordinary land entry only needs capabilities for an Archaeologist's
    // closed-border exception.
    let caps = (def.domain == Domain::Sea
        || water
        || bridge.stock_source()
        || tile.terrain == Terrain::Mountain
        || unit.kind == "archaeologist")
        .then(|| facts.capabilities(rules, id))
        .flatten();
    if facts.protected(tile, plot)
        || def.domain == Domain::Land
            && !water
            && !bridge.dry_exit_allowed(caps.is_some_and(|caps| caps.can_embark), unit.embarked)
        || def.domain == Domain::Sea && !facts.naval_edge(unit.plot, plot)
        || caps.as_ref().is_some_and(|caps| {
            // Naval passage only enables entry to land without a City Center.
            let passage = caps.domain == Domain::Sea
                && !water
                && tile.city.is_none()
                && facts.naval_passage(rules, plot);
            !super::step_terrain_entry_allowed(caps, tile, passage, bridge, unit.embarked)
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
        || facts.foreign_city(plot, published)
        || !facts.territorial_entry(rules, unit, caps.as_ref(), tile.owner)
    {
        return Landing::Blocked;
    }
    let embarked = def.domain == Domain::Land && bridge.land_arrives_embarked(unit.embarked, water);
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
        let hostile_entry = hostile
            && (!unit.embarked || !embarked)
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

fn fact_step_cost(
    rules: &Ruleset,
    facts: Facts<'_>,
    (id, unit, profile): (UnitId, &Unit, MovementCostProfile),
    to: PlotId,
    adjacent: bool,
    tunnel: impl Fn() -> bool,
) -> Option<StepCost> {
    if !adjacent && tunnel() {
        return Some(StepCost::tunnel(false));
    }
    let step = fact_step_terrain(rules, facts, unit, to, profile)?;
    let pricing = StepPricing::for_unit(rules, facts.game, id, unit);
    let mut ordinary = step_cost(unit, profile, &step, pricing, false);
    if adjacent && matches!(pricing, StepPricing::StockFormation { .. }) {
        ordinary.adjacent_tunnel_operational = tunnel().then_some(true);
        Some(ordinary)
    } else if ordinary.price > MovementPoints::from_whole(2) && tunnel() {
        Some(StepCost::tunnel(false))
    } else {
        Some(ordinary)
    }
}

/// The adjacent terrain price for an owned unit using only the actor's tile facts.
pub(crate) fn borrowed_direct_terrain_price(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: UnitId,
    to: PlotId,
) -> Option<MovementPoints> {
    let facts = Facts {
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
    step.direct_entry_allowed(&capabilities, unit).then(|| {
        step_cost(
            unit,
            profile,
            &step,
            StepPricing::for_individual(rules, unit),
            false,
        )
        .price
    })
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
        bridge: if profile.land_transition {
            facts.bridge_step(rules, unit.plot, to)
        } else {
            crate::bridges::Step::default()
        },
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
pub(crate) fn route_step(
    rules: &Ruleset,
    facts: Facts<'_>,
    id: UnitId,
    unit: &Unit,
    RouteEdge {
        to,
        adjacent,
        tunnel,
    }: RouteEdge,
) -> Option<(StepCost, bool)> {
    let profile = facts.profile(rules, id)?;
    let cost = fact_step_cost(rules, facts, (id, unit, profile), to, adjacent, || tunnel)?;
    let embarked = fact_embarked_after(rules, facts, unit, to)?;
    Some((cost, embarked))
}

pub(crate) fn route_price(
    rules: &Ruleset,
    facts: Facts<'_>,
    members: &[(UnitId, Unit)],
    cost: StepCost,
) -> Option<MovementPoints> {
    let cost = cost.with_tunnel()?;
    if cost.strict {
        let enough = if rules.id == STOCK_RULESET_ID
            && let Some(group) = tactics::active_escort(rules, facts.game, members.first()?.0)
        {
            let full = group.movement_allowance(rules, facts.game, |id| {
                let unit = &members.iter().find(|(peer, _)| *peer == id).unwrap().1;
                unit.movement_start.unwrap_or(MovementPoints::ZERO).max(
                    crate::readiness::individual_allowance(rules, facts.game, id),
                )
            });
            cost.price <= full
        } else {
            members.iter().all(|(id, unit)| {
                unit.movement_start
                    .max(facts.full_movement(rules, *id))
                    .is_some_and(|full| cost.price <= full)
            })
        };
        if !enough {
            return None;
        }
    }
    Some(cost.price)
}

fn fact_embarked_after(rules: &Ruleset, facts: Facts<'_>, unit: &Unit, to: PlotId) -> Option<bool> {
    let definition = rules.units.get(unit.kind.as_str())?;
    let water = super::is_water(facts.tile(to)?);
    Some(
        definition.domain == Domain::Land
            && facts
                .bridge_step(rules, unit.plot, to)
                .land_arrives_embarked(unit.embarked, water),
    )
}

pub(crate) fn fact_affordability(
    rules: &Ruleset,
    facts: Facts<'_>,
    id: UnitId,
    to: PlotId,
) -> Affordability {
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
        published: true,
    };
    let adjacent = geometry.distance(unit.plot, to) == Some(1);
    let tunnels = fact_tunnel_exits(facts, unit.plot, rules, id);
    let assessed = query
        .affordability(
            RouteEdge {
                to,
                adjacent,
                tunnel: tunnels.contains(&to),
            },
            |id| facts.owned_unit(id),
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
    published: bool,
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
            group
                .members()
                .all(|peer| own_unit(peer).is_some_and(|unit| unit.plot == self.unit.plot))
        })
    }

    fn has_movement(self) -> bool {
        !super::remaining_movement(self.rules, self.facts.game, self.id).is_empty()
    }

    fn stock_group(self) -> Option<tactics::EscortGroup<'a>> {
        self.group.filter(|_| self.rules.id == STOCK_RULESET_ID)
    }

    fn assess(
        self,
        to: PlotId,
        own_unit: impl Fn(UnitId) -> Option<&'a Unit>,
        occupants: impl Fn(&mut OccupantTest<'a, '_>) -> bool,
        tunnels: &[PlotId],
        quote_remaining: bool,
        cost_profile: &OnceCell<Option<MovementCostProfile>>,
    ) -> StepAssessment {
        if !self.has_movement()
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
        let complete = self.group.is_none() || self.members().all(|peer| own_unit(peer).is_some());
        if complete && !self.escort_compatible(&own_unit, |unit| Some(unit.embarked)) {
            return StepAssessment::Blocked;
        }
        if self.members().any(|member| {
            own_unit(member).is_some_and(|unit| {
                self.stock_group().is_none() && unit.movement.is_empty()
                    || !adjacent
                        && !self
                            .rules
                            .units
                            .get(unit.kind.as_str())
                            .is_some_and(|definition| definition.domain == Domain::Land)
                    || !fact_member_landing(
                        self.rules,
                        self.facts,
                        member,
                        unit,
                        to,
                        self.published,
                        &occupants,
                    )
                    .can_stop()
            })
        }) {
            return StepAssessment::Blocked;
        }
        self.step_affordability(
            RouteEdge {
                to,
                adjacent,
                tunnel,
            },
            &own_unit,
            quote_remaining,
            complete,
            Some(cost_profile),
        )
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
        edge: RouteEdge,
        own_unit: impl Fn(UnitId) -> Option<&'a Unit>,
        quote_remaining: bool,
    ) -> StepAssessment {
        if !self.has_movement()
            || !self.co_located(&own_unit)
            || self.members().any(|id| {
                own_unit(id).is_some_and(|member| {
                    self.stock_group().is_none() && member.movement.is_empty()
                        || self.facts.cliff(self.rules, member, edge.to)
                })
            })
        {
            return StepAssessment::Blocked;
        }
        let complete = self.group.is_none() || self.members().all(|peer| own_unit(peer).is_some());
        self.step_affordability(edge, own_unit, quote_remaining, complete, None)
    }

    // The caller already checked co-location, movement and cliffs.
    fn step_affordability(
        self,
        RouteEdge {
            to,
            adjacent,
            tunnel,
        }: RouteEdge,
        own_unit: impl Fn(UnitId) -> Option<&'a Unit>,
        quote_remaining: bool,
        complete: bool,
        cost_profile: Option<&OnceCell<Option<MovementCostProfile>>>,
    ) -> StepAssessment {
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
            let read_profile = || self.facts.profile(self.rules, member);
            let profile = cost_profile
                .filter(|_| member == self.id)
                .map_or_else(read_profile, |profile| *profile.get_or_init(read_profile))?;
            let mut cost = fact_step_cost(
                self.rules,
                self.facts,
                (member, unit, profile),
                to,
                adjacent,
                || tunnel,
            )?;
            if quote_remaining && profile.affected_by_zone_of_control {
                cost.stop |= self
                    .facts
                    .tile(to)
                    .and_then(|tile| {
                        let definition = self.rules.units.get(unit.kind.as_str())?;
                        let bridge = self.facts.bridge_step(self.rules, unit.plot, to);
                        ZoneOfControlTarget::target(
                            definition,
                            unit,
                            super::is_water(tile)
                                && (!profile.land_transition
                                    || bridge.land_arrives_embarked(unit.embarked, true)),
                        )
                    })
                    .is_some_and(|target| {
                        fact_zone_of_control(
                            self.rules,
                            self.facts,
                            self.geometry,
                            to,
                            target,
                            self.published,
                        )
                    });
            }
            Some(cost)
        };
        let combined = if complete {
            let mut roster = self.members();
            roster.next().and_then(cost).and_then(|first| {
                roster.try_fold(first, |combined, member| {
                    Some(combined.combine(cost(member)?))
                })
            })
        } else {
            cost(self.id)
        }
        .and_then(StepCost::with_tunnel);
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
        if let Some(group) = self.stock_group() {
            let Some(delta) = delta.filter(|_| complete) else {
                return StepAssessment::Conditional;
            };
            let budget = formation_movement(self.rules, self.facts.game, group, delta, |id| {
                own_unit(id).unwrap()
            });
            return match formation_affordability(
                combined,
                budget,
                group.has_moved(self.rules, self.facts.game),
            ) {
                Affordability::Unaffordable => StepAssessment::Blocked,
                Affordability::Unresolved => StepAssessment::Conditional,
                Affordability::Affordable => {
                    let cost = combined.unwrap();
                    let remaining = group.movement_allowance(self.rules, self.facts.game, |id| {
                        let unit = own_unit(id).unwrap();
                        let embarked = fact_embarked_after(self.rules, self.facts, unit, to)
                            .unwrap_or(unit.embarked);
                        let cap = fact_formation_transition_cap(
                            self.rules, self.facts, id, unit, to, embarked,
                        );
                        let budget = unit.movement.with_whole_bonus(delta);
                        super::effective_personal_movement(
                            self.facts.game,
                            id,
                            unit,
                            cost.remaining_after_cap(budget, cap),
                        )
                    });
                    StepAssessment::Known { remaining }
                }
            };
        }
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
            result = result.and(personal_step_affordability(
                self.rules,
                self.facts.game,
                id,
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
        let mut suggestions = Vec::with_capacity(neighbors.len() * 7);
        suggestions.extend(neighbors.iter().copied());
        suggestions.extend(neighbors.iter().flat_map(|&plot| {
            let mut adjacent = [PlotId(0); 6];
            let len = self.geometry.neighbors_into(plot, &mut adjacent).len();
            adjacent.into_iter().take(len)
        }));
        // Generated coordinates are valid. Each distinct endpoint needs one disclosed tile check.
        suggestions.sort_unstable();
        suggestions.dedup();
        suggestions.retain(|&plot| {
            plot != origin
                && self.facts.visible(plot)
                && self.facts.tile(plot).is_some_and(|tile| {
                    (tile.city.is_none() || tile.owner == Some(self.facts.actor()))
                        && (super::terrain_entry_allowed_with_passage(
                            &caps,
                            tile,
                            caps.domain == Domain::Sea
                                && self.facts.naval_passage(self.rules, plot),
                        ) || caps.domain == Domain::Land && self.facts.deck(self.rules, plot))
                })
        });
        suggestions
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

fn truth_tunnel(rules: &Ruleset, game: &Game, from: PlotId, to: PlotId) -> bool {
    crate::movement::portals::truth_exits(rules, game, from).contains(&to)
}
fn known_tunnel(
    rules: &Ruleset,
    game: &Game,
    owner: crate::ids::PlayerId,
    from: PlotId,
    to: PlotId,
) -> bool {
    game.players.get(owner).is_some_and(|player| {
        crate::movement::portals::known_exits(rules, game, owner, from, |id| {
            if player.visible.contains(&id) {
                game.board.get(id)
            } else {
                player.known_plots.get(&id)
            }
        })
        .contains(&to)
    })
}
fn fact_tunnel_exits(facts: Facts<'_>, origin: PlotId, rules: &Ruleset, id: UnitId) -> Vec<PlotId> {
    if !facts
        .capabilities(rules, id)
        .is_some_and(|caps| caps.domain == Domain::Land)
    {
        return Vec::new();
    }
    crate::movement::portals::known_exits(rules, facts.game, facts.actor, origin, |id| {
        facts.tile(id)
    })
}
