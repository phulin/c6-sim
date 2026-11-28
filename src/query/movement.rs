//! Movement costs from owned unit abilities and the facts of a single step.
use super::{Entry, EntryKnowledge, EntryOptions, Landing};
use crate::model::DistrictKind;
use crate::{
    MovementPoints, RouteTier,
    content::STOCK_RULESET_ID,
    engine::AttackTarget,
    geography::NaturalWonder,
    hex::HexGeometry,
    ids::{PlayerId, PlotId, ReligionId, UnitId},
    model::{Feature, Game, Plot, Terrain, Unit},
    rules::{Domain, Ruleset, UnitClass, UnitDef, compiled_units::UnitKind},
    tactics::{self, PromotionId},
};
use serde::{Deserialize, Serialize};
use std::{cell::OnceCell, cmp::Reverse};

pub(crate) mod observed;
pub(crate) use observed::Navigation;
use observed::{Facts, Occupant};
mod transit;
pub(crate) use transit::{
    PreparedTransit, StockRouteStep, TransitBudget, TransitWaypoint, prepare_stock_route_return,
    prepare_stock_route_step, prepare_transit, route_transit_budget, route_transit_edge,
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
    let definition = rules.units.get_kind(&unit.kind)?;
    let transition_cost = crate::civilization::complete::embark_movement_cost(rules, game, id)
        .map(MovementPoints::from_whole)
        .or_else(|| {
            unit.promotions
                .contains_id(PromotionId::Amphibious)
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
        affected_by_zone_of_control: !ignores_zone_of_control(rules, game, id, unit, definition),
        ignores_terrain: crate::religion::movement_ignores_terrain(game, unit),
        ignores_hills: crate::geography::ignores_hills(game, id),
    })
}

fn ignores_zone_of_control(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    definition: &UnitDef,
) -> bool {
    tactics::ignores_zoc(game, id)
        || matches!(
            definition.class,
            UnitClass::LightCavalry | UnitClass::HeavyCavalry | UnitClass::NavalRaider
        )
        || if rules.id == STOCK_RULESET_ID {
            matches!(
                unit.kind.as_str(),
                "viking_longship"
                    | "war_cart"
                    | "keshig"
                    | "maryannu_chariot_archer"
                    | "saka_horse_archer"
                    | "barbarian_horse_archer"
            )
        } else {
            matches!(definition.class, UnitClass::Civilian | UnitClass::Support)
        }
}

fn formation_ignores_zone_of_control(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    rules.id == STOCK_RULESET_ID
        && tactics::movement_participants(game, id).any(|member| {
            game.units.get(member).is_some_and(|unit| {
                rules.units.get_kind(&unit.kind).is_some_and(|definition| {
                    ignores_zone_of_control(rules, game, member, unit, definition)
                })
            })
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
    TerrainDiscounts::unique(unit).applies_to(plot.hills, wooded(plot))
}

pub(crate) fn promotion_terrain_discount(unit: &Unit, plot: &Plot) -> bool {
    TerrainDiscounts::promoted(unit).applies_to(plot.hills, wooded(plot))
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

fn stock_plot_surcharges(tile: &Plot, wonder: Option<NaturalWonder>) -> [i32; 2] {
    let feature = wooded(tile)
        || tile
            .feature
            .is_some_and(|feature| feature == Feature::Marsh || feature.is_fire_affected());
    [
        i32::from(tile.hills),
        wonder_surcharge(wonder) + i32::from(feature),
    ]
}

/// Raw plot Move cost for the Swap Units readiness check on ordinary land.
/// Stock land improvements add zero. Routes do not enter this cost.
pub(crate) fn stock_swap_land_plot_cost(game: &Game, plot: PlotId) -> Option<MovementPoints> {
    let tile = game.board.get(plot)?;
    if super::is_water(tile) {
        return None;
    }
    if tile.city.is_some() {
        return Some(MovementPoints::ONE);
    }
    let wonder = crate::geography::natural_wonder_at(game, plot).map(|(_, kind)| kind);
    let [terrain, feature] = stock_plot_surcharges(tile, wonder);
    Some(MovementPoints::from_whole(1 + terrain + feature))
}

fn religious_hostility(projector: Option<ReligionId>, target: ReligionId) -> bool {
    projector.is_some_and(|religion| religion != target)
}

#[derive(Clone, Copy)]
pub(super) enum ZoneOfControlTarget {
    Military(Domain),
    Religious(ReligionId, Domain),
}

impl ZoneOfControlTarget {
    fn target(definition: &UnitDef, unit: &Unit, to_water: bool) -> Option<Self> {
        let domain = if to_water {
            Domain::Sea
        } else {
            definition.domain
        };
        match definition.class {
            UnitClass::Religious if domain == Domain::Land => {
                unit.religion.map(|faith| Self::Religious(faith, domain))
            }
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
            Self::Religious(religion, domain) => {
                definition.class == UnitClass::Religious
                    && definition.domain == domain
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

    fn stock_source_projects(
        self,
        kind: &str,
        definition: &UnitDef,
        suppression: bool,
        embarked: bool,
        at_war: impl FnOnce() -> bool,
        religious_hostility: impl FnOnce(ReligionId) -> bool,
    ) -> bool {
        match self {
            Self::Religious(faith, domain) => {
                definition.class == UnitClass::Religious
                    && definition.domain == domain
                    && religious_hostility(faith)
            }
            Self::Military(domain) => {
                !embarked
                    && definition.domain == domain
                    && definition.class != UnitClass::Religious
                    && (definition.exerts_zone_of_control
                        || suppression
                        || stock_unit_projects(kind, definition.class))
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
            Self::Military(Domain::Land) | Self::Religious(..) => !river() && land_edge(),
            Self::Military(Domain::Air) => false,
        }
    }
}

fn stock_unit_projects(kind: &str, class: UnitClass) -> bool {
    match class {
        UnitClass::Melee
        | UnitClass::AntiCavalry
        | UnitClass::LightCavalry
        | UnitClass::HeavyCavalry
        | UnitClass::NavalMelee
        | UnitClass::NavalRanged
        | UnitClass::NavalCarrier
        | UnitClass::GiantDeathRobot => true,
        UnitClass::Recon => matches!(kind, "scout" | "okihtcitaw" | "highlander"),
        UnitClass::NavalRaider => matches!(kind, "privateer" | "sea_dog" | "barbary_corsair"),
        _ => false,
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
            && rules.units.get_kind(&unit.kind).is_some_and(|definition| {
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

pub(crate) fn member_can_attack(rules: &Ruleset, unit: &Unit) -> bool {
    !matches!(unit.kind.as_str(), "missionary" | "guru")
        && rules.units.get_kind(&unit.kind).is_some_and(|definition| {
            definition.melee > 0
                || definition.ranged > 0
                || definition.bombard > 0
                || unit.religious_strength > 0
        })
}

fn move_to_defender(
    rules: &Ruleset,
    facts: Facts<'_>,
    mover: &Unit,
    plot: PlotId,
    (kind, owner, embarked, hp): (&UnitKind, PlayerId, bool, i32),
) -> bool {
    hp > 0
        && facts.at_war(owner)
        && rules.units.get_kind(&mover.kind).is_some_and(|attacker| {
            rules.units.get_kind(kind).is_some_and(|defender| {
                defender.domain != Domain::Air
                    && (attacker.domain == Domain::Sea
                        || !embarked && defender.domain != Domain::Sea)
                    && (!facts.deck(rules, plot)
                        || (attacker.domain == Domain::Land)
                            == crate::bridges::deck_unit(rules, kind.as_str(), embarked))
                    && match defender.class {
                        UnitClass::Religious => false,
                        UnitClass::Civilian => {
                            attacker.domain == Domain::Sea
                                && embarked
                                && tactics::capturable_civilian_kind(rules, kind.as_str())
                        }
                        _ => true,
                    }
            })
        })
}

pub(crate) fn ordinary_move_stopped(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    rules.id == STOCK_RULESET_ID && tactics::moved_into_zone_of_control(game, id)
}

fn control_member(game: &Game, id: UnitId) -> UnitId {
    tactics::escort_group_from(&game.systems.tactics.units, id)
        .ok()
        .flatten()
        .and_then(|group| group.ordered_members().next())
        .unwrap_or(id)
}

fn stock_control_domain<'a>(
    rules: &Ruleset,
    members: impl Iterator<Item = (&'a Unit, bool)>,
) -> Option<Domain> {
    let mut land = false;
    let mut sea = false;
    for (member, embarked) in members {
        if embarked {
            return Some(Domain::Sea);
        }
        match rules.units.get_kind(&member.kind)?.domain {
            Domain::Land => land = true,
            Domain::Sea => sea = true,
            Domain::Air => {}
        }
    }
    Some(if land {
        Domain::Land
    } else if sea {
        Domain::Sea
    } else {
        Domain::Air
    })
}

fn stock_control_target(
    rules: &Ruleset,
    mover: &Unit,
    domain: Domain,
) -> Option<ZoneOfControlTarget> {
    let definition = rules.units.get_kind(&mover.kind)?;
    if definition.class == UnitClass::Religious {
        mover
            .religion
            .map(|faith| ZoneOfControlTarget::Religious(faith, domain))
    } else {
        Some(ZoneOfControlTarget::Military(domain))
    }
}

fn current_control_domain(rules: &Ruleset, game: &Game, id: UnitId) -> Option<Domain> {
    stock_control_domain(
        rules,
        tactics::movement_participants(game, id)
            .filter_map(|member| game.units.get(member).map(|unit| (unit, unit.embarked))),
    )
}

fn projectors_on_adjacent_plots(
    geometry: HexGeometry,
    (to, exception): (PlotId, Option<PlotId>),
    mut projects: impl FnMut(PlotId) -> bool,
    open: impl FnOnce() -> bool,
) -> bool {
    let mut neighbors = [PlotId(0); 6];
    let mut controlled = false;
    for &plot in geometry.neighbors_into(to, &mut neighbors) {
        if projects(plot) {
            if exception == Some(plot) {
                return !open();
            }
            controlled = true;
            if exception.is_none() {
                break;
            }
        }
    }
    controlled
}

fn stock_zone_of_control(
    rules: &Ruleset,
    game: &Game,
    (owner, target): (PlayerId, Option<ZoneOfControlTarget>),
    (to, exception): (PlotId, Option<PlotId>),
    include: impl Fn(UnitId) -> bool,
    open: impl FnOnce() -> bool,
) -> bool {
    let geometry = game.board.geometry();
    let mut buffer = [PlotId(0); 6];
    let neighbors = geometry.neighbors_into(to, &mut buffer);
    let unit_projectors = OnceCell::<[bool; 6]>::new();
    let projects_from_unit = |plot| {
        target.is_some_and(|target| {
            let sources = unit_projectors.get_or_init(|| {
                let mut sources = [false; 6];
                for (id, unit) in game.units.iter() {
                    if unit.owner == owner || unit.hp <= 0 {
                        continue;
                    }
                    let Some(index) = neighbors.iter().position(|&plot| plot == unit.plot) else {
                        continue;
                    };
                    if sources[index]
                        || game.board.is_river_crossing(unit.plot, to)
                            && game
                                .board
                                .get(unit.plot)
                                .is_none_or(|tile| tile.city.is_none())
                    {
                        continue;
                    }
                    sources[index] = rules.units.get_kind(&unit.kind).is_some_and(|source| {
                        target.stock_source_projects(
                            &unit.kind,
                            source,
                            unit.promotions.contains("suppression"),
                            unit.embarked,
                            || super::at_war(game, owner, unit.owner),
                            |faith| religious_hostility(unit.religion, faith),
                        )
                    }) && include(id);
                }
                sources
            });
            neighbors
                .iter()
                .position(|&neighbor| neighbor == plot)
                .is_some_and(|index| sources[index])
        })
    };
    projectors_on_adjacent_plots(
        geometry,
        (to, exception),
        |plot| enemy_defensible_district(rules, game, owner, plot) || projects_from_unit(plot),
        open,
    )
}

fn stock_truth_zone_of_control(
    rules: &Ruleset,
    game: &Game,
    (id, mover): (UnitId, &Unit),
    (to, exception): (PlotId, Option<PlotId>),
    domain: Domain,
    include: impl Fn(UnitId) -> bool,
) -> bool {
    stock_zone_of_control(
        rules,
        game,
        (mover.owner, stock_control_target(rules, mover, domain)),
        (to, exception),
        include,
        || stock_control_destination_open(rules, game, id, to, |_| true),
    )
}

/// Siege checks ordinary enemy projection against a plot, without a moving unit.
pub(crate) fn stock_siege_zone_of_control(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    plot: PlotId,
    domain: Domain,
) -> bool {
    stock_zone_of_control(
        rules,
        game,
        (owner, Some(ZoneOfControlTarget::Military(domain))),
        (plot, None),
        |id| crate::visibility::unit_visible(rules, game, owner, id),
        || false,
    )
}

fn stock_control_destination_open(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
    visible_foreigner: impl Fn(UnitId) -> bool,
) -> bool {
    // The ordinary plot limit is one. One qualifying occupant for any member is enough.
    !tactics::movement_participants(game, id).any(|member| {
        let Some(mover) = game.units.get(member).filter(|unit| unit.hp > 0) else {
            return false;
        };
        let Some(definition) = rules.units.get_kind(&mover.kind) else {
            return false;
        };
        game.units.iter().any(|(other, unit)| {
            if other == member
                || unit.plot != to
                || unit.hp <= 0
                || unit.kind == "spy"
                || crate::trade::is_trader(&unit.kind)
            {
                return false;
            }
            let Some(other_definition) = rules.units.get_kind(&unit.kind) else {
                return false;
            };
            let same_layer = (definition.class == UnitClass::Religious)
                == (other_definition.class == UnitClass::Religious);
            same_layer
                && other_definition.domain != Domain::Air
                && if mover.owner == unit.owner {
                    definition.domain == other_definition.domain
                        && definition.formation_class() == other_definition.formation_class()
                } else {
                    !super::at_war(game, mover.owner, unit.owner)
                        && visible_foreigner(other)
                        && (definition.class != UnitClass::Religious
                            || mover.religion == unit.religion)
                }
        })
    })
}

fn stock_step_zoc(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
    destination: PlotId,
) -> bool {
    if formation_ignores_zone_of_control(rules, game, id) {
        return false;
    }
    game.units
        .get(control_member(game, id))
        .zip(current_control_domain(rules, game, id))
        .is_some_and(|(mover, domain)| {
            stock_truth_zone_of_control(
                rules,
                game,
                (id, mover),
                (to, Some(destination)),
                domain,
                |source| crate::visibility::unit_visible(rules, game, mover.owner, source),
            )
        })
}

pub(crate) fn formation_in_zone_of_control(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    !formation_ignores_zone_of_control(rules, game, id)
        && game
            .units
            .get(control_member(game, id))
            .zip(current_control_domain(rules, game, id))
            .is_some_and(|(mover, domain)| {
                stock_truth_zone_of_control(
                    rules,
                    game,
                    (id, mover),
                    (mover.plot, None),
                    domain,
                    |source| crate::visibility::unit_visible(rules, game, mover.owner, source),
                )
            })
}

pub(crate) fn settle_zone_of_control_after_move(rules: &Ruleset, game: &mut Game, id: UnitId) {
    if rules.id == STOCK_RULESET_ID && formation_in_zone_of_control(rules, game, id) {
        tactics::set_zone_of_control_stop(game, id, true);
    }
}

pub(crate) fn recheck_zone_of_control_after_unit_loss(
    rules: &Ruleset,
    game: &mut Game,
    lost: &Unit,
) {
    if rules.id != STOCK_RULESET_ID || lost.kind == "spy" || crate::trade::is_trader(&lost.kind) {
        return;
    }
    let layer = |unit: &Unit| {
        rules.units.get_kind(&unit.kind).map(|definition| {
            (
                definition.domain == Domain::Air,
                definition.class == UnitClass::Religious,
            )
        })
    };
    let lost_layer = layer(lost);
    let cleared: Vec<_> = game
        .systems
        .tactics
        .units
        .iter()
        .filter(|(_, state)| state.moved_into_zone_of_control)
        .filter_map(|(&id, _)| {
            let unit = game.units.get(control_member(game, id))?;
            (game.board.distance(lost.plot, unit.plot) == Some(1)
                && layer(unit) == lost_layer
                && !formation_in_zone_of_control(rules, game, id))
            .then_some(id)
        })
        .collect();
    for id in cleared {
        tactics::set_zone_of_control_stop(game, id, false);
    }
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
    city_center: bool,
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
        let price = stock_price.map_or_else(|| self.price.max(peer.price), StockEdgePrice::price);
        let city_center = self.city_center || peer.city_center;
        Self {
            price: Self::cap_city_center_price(price, city_center),
            stock_price,
            adjacent_tunnel_operational: self
                .adjacent_tunnel_operational
                .zip(peer.adjacent_tunnel_operational)
                .map(|(own, peer)| own && peer),
            city_center,
            spend_up_to_price: self.spend_up_to_price && peer.spend_up_to_price,
            stop: self.stop || peer.stop,
            strict: self.strict || peer.strict,
        }
    }

    fn cap_city_center_price(price: MovementPoints, city_center: bool) -> MovementPoints {
        if city_center {
            price.min(MovementPoints::ONE)
        } else {
            price
        }
    }

    fn tunnel(stop: bool) -> Self {
        Self {
            price: MovementPoints::from_whole(2),
            stock_price: None,
            adjacent_tunnel_operational: None,
            city_center: false,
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

    pub(crate) fn route_shore_transition(self) -> bool {
        self.with_tunnel()
            .is_some_and(|cost| cost.spend_up_to_price)
    }

    fn stock_settlement(mut self, remaining: MovementPoints, can_attack: bool) -> Self {
        if self.stop && !can_attack {
            self.price = self.price.max(remaining);
        }
        self.stop = false;
        self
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
    StockIndividual,
    StockFormation { escort_mobility: bool },
}

impl StepPricing {
    fn for_unit(rules: &Ruleset, game: &Game, id: UnitId) -> Self {
        if rules.id != STOCK_RULESET_ID {
            return Self::Individual;
        }
        if tactics::is_escorted(game, id) {
            Self::StockFormation {
                escort_mobility: tactics::grants_escort_movement(rules, game, id),
            }
        } else {
            Self::for_individual(rules)
        }
    }

    fn for_individual(rules: &Ruleset) -> Self {
        if rules.id == STOCK_RULESET_ID {
            Self::StockIndividual
        } else {
            Self::Individual
        }
    }
}

#[derive(Clone, Copy)]
struct TerrainDiscounts(u8);

impl TerrainDiscounts {
    // The first three bits also index the terrain, feature, and river phases.
    const HILLS: u8 = 1 << 0;
    const WOODS: u8 = 1 << 1;
    const RIVER: u8 = 1 << 2;
    const HELICOPTER: u8 = 1 << 3;

    fn unique(unit: &Unit) -> Self {
        Self(match unit.kind.as_str() {
            "oromo_cavalry" | "khevsur" => Self::HILLS,
            "ngao_mbeba" => Self::WOODS,
            "helicopter" => Self::HELICOPTER,
            _ => 0,
        })
    }

    fn promoted(unit: &Unit) -> Self {
        let promotions = &unit.promotions;
        Self(
            u8::from(promotions.contains_id(PromotionId::Alpine)) * Self::HILLS
                | u8::from(promotions.contains_id(PromotionId::Ranger)) * Self::WOODS,
        )
    }

    fn applies_to(self, hills: bool, woods: bool) -> bool {
        hills && self.0 & Self::HILLS != 0 || woods && self.0 & Self::WOODS != 0
    }
}

// Keep query-only discounts out of the public, serializable cost profile.
struct StepCostProfile {
    base: MovementCostProfile,
    terrain_discounts: OnceCell<TerrainDiscounts>,
}

impl StepCostProfile {
    fn new(base: MovementCostProfile) -> Self {
        Self {
            base,
            terrain_discounts: OnceCell::new(),
        }
    }

    fn read(rules: &Ruleset, game: &Game, id: UnitId) -> Option<Self> {
        cost_profile(rules, game, id).map(Self::new)
    }

    fn terrain_discounts(&self, unit: &Unit) -> TerrainDiscounts {
        *self.terrain_discounts.get_or_init(|| {
            let amphibious = unit.promotions.contains_id(PromotionId::Amphibious);
            TerrainDiscounts(
                TerrainDiscounts::unique(unit).0
                    | TerrainDiscounts::promoted(unit).0
                    | u8::from(amphibious) * TerrainDiscounts::RIVER,
            )
        })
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
    const SHORE: u8 = 1 << 3;

    fn new(
        unit: &Unit,
        profile: &StepCostProfile,
        step: &StepTerrain<'_>,
        river: bool,
        shore_discount: Option<bool>,
        pricing: StepPricing,
    ) -> Self {
        let tile = step.to;
        let woods = wooded(tile);
        let [terrain, feature] = stock_plot_surcharges(tile, step.natural_wonder);
        let surcharges = [
            terrain,
            feature,
            2 * i32::from(river),
            2 * i32::from(shore_discount.is_some()),
        ];
        // Each formation member contributes its mask when prices are combined.
        let discounts =
            if matches!(pricing, StepPricing::StockIndividual) && surcharges[..3] == [0; 3] {
                0
            } else {
                profile.terrain_discounts(unit).0
            };
        let ignores_all_terrain =
            profile.base.ignores_terrain || discounts & TerrainDiscounts::HELICOPTER != 0;
        let mut ignored = if ignores_all_terrain {
            TerrainDiscounts::HILLS | TerrainDiscounts::WOODS | TerrainDiscounts::RIVER
        } else {
            let mut ignored = discounts & (TerrainDiscounts::HILLS | TerrainDiscounts::RIVER);
            if profile.base.ignores_hills {
                ignored |= TerrainDiscounts::HILLS;
            }
            if woods {
                ignored |= discounts & TerrainDiscounts::WOODS;
            }
            ignored
        };
        if shore_discount == Some(true) {
            ignored |= Self::SHORE;
        }
        Self {
            surcharges,
            ignored,
            ignored_by_mobility: if matches!(
                pricing,
                StepPricing::StockFormation {
                    escort_mobility: true
                }
            ) {
                ignored
            } else {
                0
            },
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
    profile: &StepCostProfile,
    step: &StepTerrain<'_>,
    pricing: StepPricing,
    zone_of_control: bool,
) -> StepCost {
    let base = &profile.base;
    let (from_water, to_water) = step.bridge.cliff_surfaces(
        unit.embarked,
        super::is_water(step.from),
        super::is_water(step.to),
    );
    let stock_bridge = step.bridge.stock();
    let transition = base.land_transition && !stock_bridge && from_water != to_water;
    let stock = !matches!(pricing, StepPricing::Individual);
    let stock_formation = matches!(pricing, StepPricing::StockFormation { .. });
    let to_city_center = stock && step.to.city.is_some();
    let from_city_center = stock && step.from.city.is_some();
    let river = step.river_crossing
        && !stock_bridge
        && !from_city_center
        && !to_city_center
        && (!stock_formation || !from_water && !to_water);
    let mut stock_price = None;
    let price = if base.naval {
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
            base.embark_cost
        } else {
            base.disembark_cost
        };
        let shore_discount = Some(
            step.embark_facility
                || directional_cost.is_some_and(|cost| cost <= MovementPoints::ONE),
        );
        match pricing {
            StepPricing::StockFormation { .. } => {
                let phases =
                    StockEdgePrice::new(unit, profile, step, false, shore_discount, pricing);
                stock_price = Some(phases);
                phases.price()
            }
            StepPricing::StockIndividual if directional_cost != Some(MovementPoints::ZERO) => {
                StockEdgePrice::new(unit, profile, step, false, shore_discount, pricing).price()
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
    } else if stock_formation {
        let phases = StockEdgePrice::new(unit, profile, step, river, None, pricing);
        stock_price = Some(phases);
        phases.price()
    } else if matches!(pricing, StepPricing::StockIndividual)
        && base.land_transition
        && !stock_bridge
        && step.natural_wonder.is_none()
    {
        StockEdgePrice::new(unit, profile, step, river, None, pricing).price()
    } else {
        let hills = step.to.hills;
        let woods = wooded(step.to);
        if base.ignores_terrain
            || (hills || woods) && profile.terrain_discounts(unit).applies_to(hills, woods)
        {
            MovementPoints::ONE
        } else {
            let feature = woods
                || step
                    .to
                    .feature
                    .is_some_and(|feature| feature == Feature::Marsh || feature.is_fire_affected());
            MovementPoints::from_whole(
                1 + 2 * i32::from(river)
                    + i32::from(hills && !base.ignores_hills)
                    + wonder_surcharge(step.natural_wonder)
                    + i32::from(feature),
            )
        }
    };
    StepCost {
        price: StepCost::cap_city_center_price(price, to_city_center),
        stock_price,
        adjacent_tunnel_operational: None,
        city_center: to_city_center,
        spend_up_to_price: transition,
        stop: base.affected_by_zone_of_control && zone_of_control,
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
                    district.kind,
                    DistrictKind::Harbor | DistrictKind::Cothon | DistrictKind::RoyalNavyDockyard
                ) && crate::production::district_operational(district)
            })
}

pub(super) fn truth_cost(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
) -> Result<MovementPoints, String> {
    let unit = game.units.get(id).ok_or("unknown unit")?;
    let mut cost = member_cost(rules, game, id, to, EntryOptions::default())?.0;
    for peer in tactics::movement_participants(game, id).skip(1) {
        cost = cost.combine(member_cost(rules, game, peer, to, EntryOptions::default())?.0);
    }
    let mut cost = cost
        .with_tunnel()
        .ok_or("known tunnel route is obstructed")?;
    if rules.id == STOCK_RULESET_ID && stock_step_zoc(rules, game, id, to, to) {
        cost.stop = true;
        let delta = emergency_movement_delta(game, unit, to);
        let group = tactics::active_escort(rules, game, id);
        let budget = group.map_or_else(
            || unit.movement.with_whole_bonus(delta),
            |group| formation_movement(rules, game, group, delta, |id| game.units.get(id).unwrap()),
        );
        let max = group.map_or_else(
            || movement_start(rules, game, id, unit).unwrap_or_default(),
            |group| {
                group.movement_allowance(rules, game, |id| {
                    crate::readiness::stored_allowance(rules, game, id)
                })
            },
        );
        let can_attack = tactics::movement_participants(game, id).any(|id| {
            game.units
                .get(id)
                .is_some_and(|unit| member_can_attack(rules, unit))
        });
        cost = cost.stock_settlement(if budget.is_empty() { max } else { budget }, can_attack);
    }
    Ok(cost.price)
}

/// Price the formation's melee step based on terrain. Combat admission checks
/// the approach and can target an occupied plot.
pub(crate) fn melee_entry_cost(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
) -> Option<MovementPoints> {
    let cost = |id| {
        let unit = game.units.get(id)?;
        let definition = rules.units.get_kind(&unit.kind)?;
        let profile = StepCostProfile::read(rules, game, id)?;
        let step = truth_step_terrain(rules, game, unit, to, definition.domain).ok()?;
        Some(step_cost(
            unit,
            &profile,
            &step,
            StepPricing::for_unit(rules, game, id),
            false,
        ))
    };
    let combined = tactics::movement_participants(game, id)
        .skip(1)
        .try_fold(cost(id)?, |combined, peer| {
            Some(combined.combine(cost(peer)?))
        })?;
    let price = if stock_step_zoc(rules, game, id, to, to) {
        combined
            .price
            .max(crate::readiness::movement_allowance(rules, game, id))
    } else {
        combined.price
    };
    Some(price)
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
    let profile = StepCostProfile::read(rules, game, id)?;
    let step = truth_step_terrain(rules, game, unit, to, capabilities.domain).ok()?;
    step.direct_entry_allowed(&capabilities, unit).then(|| {
        step_cost(
            unit,
            &profile,
            &step,
            StepPricing::for_individual(rules),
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
    let Some(definition) = rules.units.get_kind(&unit.kind) else {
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
                && rules.units.get_kind(&other.kind).is_some_and(|source| {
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
            && (tile.city.is_some() || operational_defensive_district(rules, game, tile).is_some())
    })
}

fn operational_defensive_district<'a>(
    rules: &Ruleset,
    game: &'a Game,
    tile: &Plot,
) -> Option<&'a crate::model::District> {
    defensible_district_on_tile(rules, game, tile)
        .filter(|district| crate::production::district_operational(district))
}

pub(crate) fn stock_enemy_defensive_district<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    plot: PlotId,
    tile: &Plot,
) -> Option<&'a crate::model::District> {
    if rules.id != STOCK_RULESET_ID || tile.city.is_some() {
        return None;
    }
    let district = operational_defensive_district(rules, game, tile)?;
    let city = game.cities.get(district.city)?;
    (district.plot == plot && super::at_war(game, actor, city.owner)).then_some(district)
}

pub(super) fn stock_neutral_defensive_district_blocks_entry(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
    tile: &Plot,
) -> bool {
    defensible_district_on_tile(rules, game, tile)
        .filter(|district| district.plot == plot)
        .and_then(|district| game.cities.get(district.city))
        .is_some_and(|city| {
            city.owner != actor
                && !super::at_war(game, actor, city.owner)
                && tactics::historical_district_base_strength(game, city) > 0
        })
}

pub(crate) fn garrison_depleted(district: &crate::model::District) -> bool {
    district
        .fortification
        .as_ref()
        .is_some_and(|fort| fort.inner_hp == 0)
}

#[derive(Clone, Copy)]
pub(super) struct AttackPlacementEnemy {
    id: UnitId,
    melee: i32,
    entry_order: Option<u64>,
    domain: Domain,
    patrolling: bool,
}

impl AttackPlacementEnemy {
    pub(super) fn consider(
        best: &mut Option<Self>,
        rules: &Ruleset,
        game: &Game,
        mover: &UnitKind,
        (id, resident): (UnitId, &Unit),
        patrolling: impl FnOnce() -> bool,
    ) {
        let Some(layer) = rules.stock_unit_location_layer(mover) else {
            return;
        };
        // A Spy's team-only visibility still excludes it during a checked step.
        if resident.kind == "spy" || rules.stock_unit_location_layer(&resident.kind) != Some(layer)
        {
            return;
        }
        let Some(definition) = rules.units.get_kind(&resident.kind) else {
            return;
        };
        let strengths = tactics::stock_raw_combat_strengths(rules, game, id, resident, definition);
        if !strengths.is_combat() {
            return;
        }
        let entry_order = game.units.plot_entry_order(id);
        let rank = |melee, order, id| (melee, Reverse(order), Reverse(id));
        if best.is_none_or(|old| {
            rank(strengths.melee, entry_order, id) > rank(old.melee, old.entry_order, old.id)
        }) {
            *best = Some(Self {
                id,
                melee: strengths.melee,
                entry_order,
                domain: definition.domain,
                patrolling: patrolling(),
            });
        }
    }

    pub(super) fn blocking_unit(self) -> Option<UnitId> {
        (self.domain != Domain::Air || self.patrolling).then_some(self.id)
    }
}

pub(super) fn may_enter_defensive_district(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    definition: &UnitDef,
) -> bool {
    let strengths = tactics::stock_raw_combat_strengths(rules, game, id, unit, definition);
    strengths.ranged <= strengths.melee && strengths.bombard <= strengths.melee
}

pub(crate) fn defensible_district_on_tile<'a>(
    rules: &Ruleset,
    game: &'a Game,
    tile: &Plot,
) -> Option<&'a crate::model::District> {
    game.districts.get(tile.district?).filter(|district| {
        rules
            .districts
            .get(district.kind)
            .is_some_and(|definition| definition.defensible)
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
    if ordinary_move_stopped(rules, game, id) {
        return Err("unit movement is stopped by Zone of Control until its next turn".into());
    }
    prepare_placement(rules, game, id, to, to)
}

/// Price an adjacent Swap Units leg against the live board. Only the specified
/// counterpart's members may be treated as already leaving the destination.
pub(crate) fn prepare_stock_swap_step(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
    counterpart: Option<UnitId>,
    disclosed_only: bool,
) -> Result<StepPlan, String> {
    let unit = game
        .units
        .get(id)
        .ok_or("Swap Units participant is missing")?;
    if game.board.distance(unit.plot, to) != Some(1) {
        return Err("Swap Units requires adjacent plots".into());
    }
    if ordinary_move_stopped(rules, game, id) {
        return Err("Swap Units participant is stopped by Zone of Control".into());
    }
    if super::remaining_movement(rules, game, id).is_empty() {
        return Err("Swap Units participant has no usable movement".into());
    }
    let group = tactics::active_escort(rules, game, id);
    if group.is_none() && tactics::is_escorted(game, id) {
        return Err("Swap Units requires a co-located escort formation".into());
    }
    let mut excluded: Vec<_> = tactics::movement_participants(game, id).collect();
    if let Some(counterpart) = counterpart {
        excluded.extend(tactics::movement_participants(game, counterpart));
    }
    let knowledge = if disclosed_only {
        EntryKnowledge::Disclosed
    } else {
        EntryKnowledge::Truth
    };
    resolve_step(
        rules,
        game,
        id,
        (to, to),
        EntryOptions {
            knowledge,
            excluded: &excluded,
            ..EntryOptions::default()
        },
        group,
    )
}

pub(crate) fn prepare_placement(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
    destination: PlotId,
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
                .get_kind(&participant.kind)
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
    let knowledge = if visible {
        EntryKnowledge::ClassifyHidden
    } else {
        EntryKnowledge::Truth
    };
    let entry = EntryOptions {
        knowledge,
        ..EntryOptions::default()
    };
    match resolve_step(rules, game, id, (to, destination), entry, group) {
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
    (to, destination): (PlotId, PlotId),
    entry: EntryOptions<'_>,
    group: Option<tactics::EscortGroup<'_>>,
) -> Result<StepPlan, String> {
    let (mut cost, mut hidden_block) = member_cost(rules, game, id, to, entry)?;
    for peer in tactics::movement_participants(game, id).skip(1) {
        let (peer_cost, peer_block) = member_cost(rules, game, peer, to, entry)?;
        cost = cost.combine(peer_cost);
        hidden_block |= peer_block;
    }
    let plan = settle_step_cost(rules, game, id, (to, destination), cost, group)
        .map_err(StepSettlementError::reason)?;
    if hidden_block {
        return Ok(stopped_step(game, id));
    }
    Ok(plan)
}

enum StepSettlementError {
    Obstructed(&'static str),
    Unaffordable(&'static str),
}

impl StepSettlementError {
    fn reason(self) -> &'static str {
        match self {
            Self::Obstructed(reason) | Self::Unaffordable(reason) => reason,
        }
    }
}

fn settle_step_cost(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    (to, destination): (PlotId, PlotId),
    cost: StepCost,
    group: Option<tactics::EscortGroup<'_>>,
) -> Result<StepPlan, StepSettlementError> {
    use StepSettlementError::{Obstructed, Unaffordable};
    let mut cost = cost
        .with_tunnel()
        .ok_or(Obstructed("known tunnel route is obstructed"))?;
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
            return Err(Obstructed("destination would break the escort formation"));
        }
    }
    let stock = rules.id == STOCK_RULESET_ID;
    let stock_group = group.filter(|_| stock);
    let lead = game.units.get(id).unwrap();
    let delta = emergency_movement_delta(game, lead, to);
    let budget = stock_group.map_or_else(
        || lead.movement.with_whole_bonus(delta),
        |group| {
            formation_movement(rules, game, group, delta, |member| {
                game.units.get(member).unwrap()
            })
        },
    );
    if stock && stock_step_zoc(rules, game, id, to, destination) {
        cost.stop = true;
        let can_attack = tactics::movement_participants(game, id).any(|id| {
            game.units
                .get(id)
                .is_some_and(|unit| member_can_attack(rules, unit))
        });
        cost = cost.stock_settlement(budget, can_attack);
    }
    if let Some(group) = stock_group {
        if formation_affordability(Some(cost), budget, group.has_moved(rules, game))
            != Affordability::Affordable
        {
            return Err(Unaffordable("insufficient movement for terrain"));
        }
    }
    let step = |id| {
        let unit = game
            .units
            .get(id)
            .ok_or(Obstructed("missing movement participant"))?;
        if stock_group.is_some() {
            Ok(charged_step(rules, game, id, unit, to, cost))
        } else {
            member_step(rules, game, id, unit, to, cost).map_err(Unaffordable)
        }
    };
    let member = step(id)?;
    let companions = tactics::movement_participants(game, id)
        .skip(1)
        .map(step)
        .collect::<Result<_, _>>()?;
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
    let embarked = crate::bridges::embarked_after(rules, game, unit, to);
    let cap = truth_transition_cap(rules, game, id, unit, to, embarked);
    Ok(MemberStep {
        id,
        remaining: cost.remaining_after_cap(budget, cap),
        allowance,
        embarked,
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
    let cap = truth_transition_cap(rules, game, id, unit, to, embarked);
    MemberStep {
        id,
        remaining: cost.remaining_after_cap(unit.movement.with_whole_bonus(delta), cap),
        allowance: movement_start(rules, game, id, unit)
            .map(|allowance| allowance.with_whole_bonus(delta)),
        embarked,
    }
}

fn transition_cap(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    destination: (PlotId, &Plot, i32),
    embarked: bool,
) -> Option<MovementPoints> {
    if rules.id != STOCK_RULESET_ID || unit.embarked == embarked {
        return None;
    }
    super::personal_movement_on_surface(rules, game, id, unit, destination, embarked)
}

pub(crate) fn truth_transition_cap(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    to: PlotId,
    embarked: bool,
) -> Option<MovementPoints> {
    transition_cap(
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

fn fact_transition_cap(
    rules: &Ruleset,
    facts: Facts<'_>,
    id: UnitId,
    unit: &Unit,
    to: PlotId,
    embarked: bool,
) -> Option<MovementPoints> {
    let tile = facts.tile(to)?;
    transition_cap(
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
    let profile = StepCostProfile::read(rules, game, id)?;
    let (cost, entry) = member_cost_with_profile(
        rules,
        game,
        (id, unit, &profile),
        to,
        EntryOptions {
            knowledge: EntryKnowledge::ClassifyHidden,
            excluded: ignored_combat,
            ..EntryOptions::default()
        },
    )
    .ok()?;
    // Concealed blockers are checked again when the chosen step is executed.
    let landing = match entry {
        Entry::Known(landing) => landing,
        Entry::HiddenBlock => Landing::Open,
    };
    let mut cost = cost.with_tunnel()?;
    let stock_stop = rules.id == STOCK_RULESET_ID && stock_step_zoc(rules, game, id, to, to);
    if stock_stop {
        cost.stop = true;
        cost = cost.stock_settlement(unit.movement, member_can_attack(rules, unit));
    }
    let mut step = member_step(rules, game, id, unit, to, cost).ok()?;
    if stock_stop {
        // A one-turn homeland search can end here, but cannot continue from this tile.
        step.remaining = MovementPoints::ZERO;
    }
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
    let Some(def) = rules.units.get_kind(&unit.kind) else {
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
    mut options: EntryOptions<'_>,
) -> Result<(StepCost, bool), String> {
    let unit = game.units.get(id).ok_or("unknown unit")?;
    let profile = StepCostProfile::read(rules, game, id).ok_or("unknown movement capabilities")?;
    options.formation_capture = true;
    let (cost, entry) = member_cost_with_profile(rules, game, (id, unit, &profile), to, options)?;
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
    options: EntryOptions<'_>,
) -> Result<(StepCost, Entry), String> {
    let profile = StepCostProfile::new(profile);
    member_cost_with_profile(rules, game, (id, unit, &profile), to, options)
}

fn member_cost_with_profile(
    rules: &Ruleset,
    game: &Game,
    (id, unit, profile): (UnitId, &Unit, &StepCostProfile),
    to: PlotId,
    options: EntryOptions<'_>,
) -> Result<(StepCost, Entry), String> {
    let definition = rules
        .units
        .get_kind(&unit.kind)
        .ok_or("unknown unit kind")?;
    let adjacent = game.board.distance(unit.plot, to) == Some(1);
    if !adjacent
        && (definition.domain != Domain::Land
            || !known_tunnel(rules, game, unit.owner, unit.plot, to))
    {
        return Err("destination is not adjacent".into());
    }
    let entry = super::assess_entry_for(rules, game, id, unit, to, options);
    if entry == Entry::Known(Landing::Blocked) {
        return Err("destination is impassable, closed, or occupied".into());
    }
    let step = truth_step_terrain(rules, game, unit, to, definition.domain)?;
    let zone_of_control = rules.id != STOCK_RULESET_ID
        && profile.base.affected_by_zone_of_control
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
            let pricing = StepPricing::for_unit(rules, game, id);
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
    if rules.id == STOCK_RULESET_ID {
        let has_moved = tactics::escort_movement_marked(game, id)
            || allowance.is_some_and(|full| remaining < full);
        formation_affordability(cost, remaining, has_moved)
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
        super::effective_personal_movement(
            rules,
            game,
            id,
            unit,
            unit.movement.with_whole_bonus(delta),
        )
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
                    .get_kind(occupant.kind)
                    .is_some_and(|definition| {
                        facts.projects_zoc(occupant, definition, target, false)
                    })
        })
    })
}

fn stock_fact_zone_of_control(
    rules: &Ruleset,
    facts: Facts<'_>,
    published: bool,
    (id, mover): (UnitId, &Unit),
    (to, exception): (PlotId, Option<PlotId>),
    domain: Domain,
) -> bool {
    let target = stock_control_target(rules, mover, domain);
    let Some(geometry) = facts.geometry() else {
        return false;
    };
    projectors_on_adjacent_plots(
        geometry,
        (to, exception),
        |plot| {
            facts.visible(plot)
                && (enemy_defensible_district(rules, facts.game, mover.owner, plot)
                    || target.is_some_and(|target| {
                        (!facts.river(plot, to)
                            || facts.tile(plot).is_some_and(|tile| tile.city.is_some()))
                            && facts.units_at_with_publication(rules, plot, published, |unit| {
                                unit.owner != facts.actor()
                                    && unit.hp > 0
                                    && rules.units.get_kind(unit.kind).is_some_and(|definition| {
                                        facts.projects_zoc(unit, definition, target, true)
                                    })
                            })
                    }))
        },
        || {
            stock_control_destination_open(rules, facts.game, id, to, |foreign| {
                facts.units_at_with_publication(rules, to, published, |unit| unit.id == foreign)
            })
        },
    )
}

/// Whether the acting formation's current plot is controlled under stock rules.
pub(crate) fn observed_formation_in_zone_of_control(
    rules: &Ruleset,
    facts: Facts<'_>,
    id: UnitId,
    published: bool,
) -> bool {
    !formation_ignores_zone_of_control(rules, facts.game, id)
        && facts
            .owned_unit(control_member(facts.game, id))
            .zip(current_control_domain(rules, facts.game, id))
            .is_some_and(|(mover, domain)| {
                stock_fact_zone_of_control(
                    rules,
                    facts,
                    published,
                    (id, mover),
                    (mover.plot, None),
                    domain,
                )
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
                && rules.units.get_kind(&unit.kind).is_some_and(|definition| {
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RouteLanding {
    Move,
    Attack,
    AttackPlacement,
    OperationReachability { assault: bool },
}

/// City Defense's CanReach selects from the board's actual location layer.
/// The projected route still checks the terrain and shore transition separately.
pub(crate) fn stock_operation_landing_mode(
    rules: &Ruleset,
    facts: Facts<'_>,
    (plot, tile): (PlotId, &Plot),
    attacker: Option<UnitId>,
) -> Option<RouteLanding> {
    let Some(attacker) = attacker.and_then(|id| facts.owned_unit(id)) else {
        return Some(RouteLanding::OperationReachability { assault: false });
    };
    let game = facts.game;
    let mut foreign = None;
    let mut enemy = None;
    let consider = |best: &mut Option<(i32, bool)>, strength, embarked| {
        if best.is_none_or(|(old, _)| strength > old) {
            *best = Some((strength, embarked));
        }
    };
    for occupant in game.main_plot_occupants_in_entry_order(rules, plot) {
        let (owner, embarked, strength) = match occupant {
            crate::model::MainPlotOccupant::Unit(id) => {
                let unit = game.units.get(id).unwrap();
                if unit.owner == attacker.owner || unit.hp <= 0 {
                    continue;
                }
                let Some(definition) = rules.units.get_kind(&unit.kind) else {
                    continue;
                };
                (
                    unit.owner,
                    unit.embarked,
                    tactics::stock_raw_combat_strengths(rules, game, id, unit, definition).melee,
                )
            }
            crate::model::MainPlotOccupant::GreatPerson(index) => {
                let person = &game.systems.culture.people[index as usize];
                if person.owner == attacker.owner || person.charges == 0 {
                    continue;
                }
                (person.owner, person.embarked(game), 0)
            }
        };
        consider(&mut foreign, strength, embarked);
        if facts.at_war(owner) {
            consider(&mut enemy, strength, embarked);
        }
    }
    if attacker.embarked
        && (enemy.is_some_and(|(_, embarked)| embarked)
            || foreign.is_some_and(|(_, embarked)| embarked))
    {
        return None;
    }
    let assault = enemy.is_some()
        || tile
            .city
            .and_then(|id| game.cities.get(id))
            .is_some_and(|city| city.plot == plot && facts.at_war(city.owner))
        || stock_enemy_defensive_district(rules, game, facts.actor(), plot, tile).is_some();
    Some(RouteLanding::OperationReachability { assault })
}

fn fact_member_landing<'a>(
    rules: &Ruleset,
    facts: Facts<'a>,
    (id, unit, def): (UnitId, &Unit, &UnitDef),
    (plot, tile, bridge): (PlotId, &'a Plot, crate::bridges::Step),
    (published, mode): (bool, RouteLanding),
    capabilities: impl FnOnce() -> Option<super::MovementCapabilities>,
    occupants: impl FnOnce(&mut OccupantTest<'a, '_>) -> bool,
) -> Landing {
    let operation = matches!(mode, RouteLanding::OperationReachability { .. });
    let assault = matches!(
        mode,
        RouteLanding::Attack | RouteLanding::OperationReachability { assault: true }
    );
    let defensive_district = if operation {
        stock_enemy_defensive_district(rules, facts.game, facts.actor(), plot, tile)
    } else {
        facts.stock_enemy_defensive_district(rules, plot)
    };
    if defensive_district.is_some_and(|district| {
        !assault && mode != RouteLanding::AttackPlacement
            || mode == RouteLanding::AttackPlacement && !garrison_depleted(district)
            || !may_enter_defensive_district(rules, facts.game, id, unit, def)
    }) {
        return Landing::Blocked;
    }
    let water = super::is_water(tile);
    // Ordinary land entry only needs capabilities for an Archaeologist's
    // closed-border exception.
    let caps = (def.domain == Domain::Sea
        || water
        || bridge.stock_source()
        || tile.terrain == Terrain::Mountain
        || unit.kind == "archaeologist")
        .then(capabilities)
        .flatten();
    let protected = || {
        if operation {
            stock_neutral_defensive_district_blocks_entry(
                rules,
                facts.game,
                facts.actor(),
                plot,
                tile,
            )
        } else {
            facts.protected(rules, tile, plot)
        }
    };
    if !assault && protected()
        || def.domain == Domain::Land
            && !water
            && !bridge.dry_exit_allowed(caps.is_some_and(|caps| caps.can_embark), unit.embarked)
        || rules.id != STOCK_RULESET_ID
            && def.domain == Domain::Sea
            && !facts.naval_edge(unit.plot, plot)
        || caps.as_ref().is_some_and(|caps| {
            if caps.domain == Domain::Sea {
                !super::terrain_entry_allowed_with_naval_access(
                    rules,
                    caps,
                    tile,
                    !water
                        && if operation {
                            crate::canals::naval_access(rules, facts.game, plot)
                        } else {
                            facts.naval_access(rules, plot)
                        },
                )
            } else {
                !super::step_terrain_entry_allowed(caps, tile, false, bridge, unit.embarked)
            }
        })
    {
        return Landing::Blocked;
    }
    if !operation && !facts.visible(plot) {
        return Landing::Open;
    }
    if facts
        .wonder(plot)
        .is_some_and(|wonder| !crate::geography::definition(wonder).passable)
        || !assault
            && if operation {
                tile.city
                    .and_then(|id| facts.game.cities.get(id))
                    .is_some_and(|city| city.plot == plot && city.owner != unit.owner)
            } else {
                facts.foreign_city(plot, published)
            }
        || !facts.territorial_entry(rules, unit, caps.as_ref(), tile.owner)
    {
        return Landing::Blocked;
    }
    if assault {
        return Landing::StopOnly;
    }
    let embarked = def.domain == Domain::Land && bridge.land_arrives_embarked(unit.embarked, water);
    let mover = super::OccupancyLayer::new(def.domain, def.class, embarked);
    let arriving_on_deck = def.domain == Domain::Land && !embarked;
    let deck = if operation {
        crate::bridges::deck(rules, facts.game, plot)
    } else {
        facts.deck(rules, plot)
    };
    let surface = deck.then_some(arriving_on_deck);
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
    let mut enemy = None;
    occupants(&mut |other| {
        let hostile = facts.at_war(other.owner);
        if defensive_district.is_some() && hostile && other.hp > 0 {
            other.consider_attack_placement_enemy(rules, facts.game, plot, &unit.kind, &mut enemy);
        }
        if other.id == id
            || surface.is_some_and(|land| {
                land != crate::bridges::deck_unit(rules, other.kind.as_str(), other.embarked)
            })
        {
            return false;
        }
        let hostile_entry = hostile
            && (tactics::hostile_entry_allowed_on_surface(
                rules,
                unit,
                embarked,
                (other.kind.as_str(), other.embarked),
            ) || (!unit.embarked || !embarked)
                && other.grounded_at_airfield
                && !water
                && crate::air::blocking_surface_unit(rules, &unit.kind)
                || tactics::stock_escort_can_enter_civilian_tile(
                    rules,
                    facts.game,
                    id,
                    (unit.embarked, embarked),
                    (other.kind.as_str(), other.embarked),
                ));
        landing = landing.combine(super::occupancy_landing(
            mover,
            super::OccupancyLayer::for_unit_kind(rules, other.kind, other.embarked),
            other.owner == facts.actor(),
            hostile,
            hostile_entry,
            other.kind.as_str() == "spy",
        ));
        landing == Landing::Blocked
    });
    if enemy
        .and_then(AttackPlacementEnemy::blocking_unit)
        .is_some()
    {
        Landing::Blocked
    } else {
        landing
    }
}

fn fact_step_cost(
    rules: &Ruleset,
    facts: Facts<'_>,
    (id, unit, profile): (UnitId, &Unit, MovementCostProfile),
    to: PlotId,
    adjacent: bool,
    tunnel: impl Fn() -> bool,
) -> Option<StepCost> {
    let profile = StepCostProfile::new(profile);
    fact_step_cost_with_profile(rules, facts, (id, unit, &profile), to, adjacent, tunnel)
}

fn fact_step_cost_with_profile(
    rules: &Ruleset,
    facts: Facts<'_>,
    (id, unit, profile): (UnitId, &Unit, &StepCostProfile),
    to: PlotId,
    adjacent: bool,
    tunnel: impl Fn() -> bool,
) -> Option<StepCost> {
    fact_step_cost_with_terrain(rules, facts, (id, unit, profile), adjacent, tunnel, || {
        fact_step_terrain(rules, facts, unit, to, &profile.base)
    })
}

fn fact_step_cost_with_terrain<'a>(
    rules: &Ruleset,
    facts: Facts<'_>,
    (id, unit, profile): (UnitId, &Unit, &StepCostProfile),
    adjacent: bool,
    tunnel: impl Fn() -> bool,
    terrain: impl FnOnce() -> Option<StepTerrain<'a>>,
) -> Option<StepCost> {
    if !adjacent && tunnel() {
        return Some(StepCost::tunnel(false));
    }
    let step = terrain()?;
    let pricing = StepPricing::for_unit(rules, facts.game, id);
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
    let profile = StepCostProfile::read(rules, game, id)?;
    let step = fact_step_terrain(rules, facts, unit, to, &profile.base)?;
    step.direct_entry_allowed(&capabilities, unit).then(|| {
        step_cost(
            unit,
            &profile,
            &step,
            StepPricing::for_individual(rules),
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
    profile: &MovementCostProfile,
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

/// Disclosed terrain shared by the projected members traversing one route edge.
pub(crate) struct RouteEdgeFacts<'a, 'r> {
    rules: &'r Ruleset,
    facts: Facts<'a>,
    from: PlotId,
    to: PlotId,
    destination: &'a Plot,
    actual_terrain: bool,
    operation_placement: bool,
    source: OnceCell<Option<&'a Plot>>,
    bridge: OnceCell<crate::bridges::Step>,
}

impl<'a, 'r> RouteEdgeFacts<'a, 'r> {
    pub(crate) fn new(
        rules: &'r Ruleset,
        facts: Facts<'a>,
        from: PlotId,
        to: PlotId,
        destination: &'a Plot,
    ) -> Self {
        Self {
            rules,
            facts,
            from,
            to,
            destination,
            actual_terrain: false,
            operation_placement: false,
            source: OnceCell::new(),
            bridge: OnceCell::new(),
        }
    }

    /// Stock NPC reachability prices terrain from the board. City Defense also
    /// checks live placement facts on revealed plots.
    pub(crate) fn with_actual_terrain(mut self, operation_placement: bool) -> Self {
        self.actual_terrain = true;
        self.operation_placement = operation_placement;
        self
    }

    fn source(&self) -> Option<&'a Plot> {
        *self.source.get_or_init(|| {
            if self.actual_terrain {
                self.facts.game.board.get(self.from)
            } else {
                self.facts.tile(self.from)
            }
        })
    }

    fn bridge(&self) -> crate::bridges::Step {
        *self.bridge.get_or_init(|| {
            if self.operation_placement {
                return crate::bridges::step(self.rules, self.facts.game, self.from, self.to);
            }
            self.facts.bridge_step_with_tiles(
                self.rules,
                (self.from, self.source()),
                (self.to, self.destination),
            )
        })
    }

    fn terrain(
        &self,
        unit: &Unit,
        domain: Domain,
        profile: &MovementCostProfile,
    ) -> Option<StepTerrain<'a>> {
        if self.actual_terrain {
            return truth_step_terrain(self.rules, self.facts.game, unit, self.to, domain).ok();
        }
        let from = self.source()?;
        Some(StepTerrain {
            from,
            to: self.destination,
            // Both remembered endpoints are present.
            river_crossing: self.facts.game.board.is_river_crossing(self.from, self.to),
            natural_wonder: self.facts.wonder(self.to),
            embark_facility: self.facts.embark_facility(self.from)
                || self.facts.embark_facility(self.to),
            bridge: if profile.land_transition {
                self.bridge()
            } else {
                crate::bridges::Step::default()
            },
        })
    }
}

/// Facts derived from the fixed game and rules during a route search.
/// The unit passed to each edge query carries the projected plot and embarkation.
pub(crate) struct RouteMemberFacts<'r> {
    id: UnitId,
    definition: &'r UnitDef,
    profile: OnceCell<Option<StepCostProfile>>,
    capabilities: OnceCell<Option<super::MovementCapabilities>>,
}

impl<'r> RouteMemberFacts<'r> {
    pub(crate) fn new(rules: &'r Ruleset, id: UnitId, unit: &Unit) -> Option<Self> {
        let definition = crate::unit_orders::route_definition(rules, unit)?;
        Some(Self {
            id,
            definition,
            profile: OnceCell::new(),
            capabilities: OnceCell::new(),
        })
    }

    pub(crate) fn domain(&self) -> Domain {
        self.definition.domain
    }

    pub(crate) fn landing<'a>(
        &self,
        edge: &RouteEdgeFacts<'a, '_>,
        unit: &Unit,
        flags: (bool, RouteLanding),
        occupants: impl FnOnce(&mut OccupantTest<'a, '_>) -> bool,
    ) -> Landing {
        let (rules, facts, to) = (edge.rules, edge.facts, edge.to);
        let cliff = if edge.operation_placement {
            crate::cliffs::blocked_for(rules, facts.game, unit, to)
        } else {
            facts.cliff_with(rules, unit, to, || {
                (edge.source(), Some(edge.destination), edge.bridge())
            })
        };
        if cliff {
            return Landing::Blocked;
        }
        fact_member_landing(
            rules,
            facts,
            (self.id, unit, self.definition),
            (to, edge.destination, edge.bridge()),
            flags,
            || {
                *self
                    .capabilities
                    .get_or_init(|| facts.capabilities(rules, self.id))
            },
            occupants,
        )
    }

    /// Estimate a future move using remembered facts. The normal step resolver
    /// still handles actual movement admission and Zone of Control.
    pub(crate) fn step(
        &self,
        edge_facts: &RouteEdgeFacts<'_, '_>,
        unit: &Unit,
        RouteEdge {
            adjacent, tunnel, ..
        }: RouteEdge,
    ) -> Option<(StepCost, bool)> {
        let (rules, facts) = (edge_facts.rules, edge_facts.facts);
        let profile = self
            .profile
            .get_or_init(|| StepCostProfile::read(rules, facts.game, self.id))
            .as_ref()?;
        let cost = fact_step_cost_with_terrain(
            rules,
            facts,
            (self.id, unit, profile),
            adjacent,
            || tunnel,
            || edge_facts.terrain(unit, self.domain(), &profile.base),
        )?;
        let embarked = self.domain() == Domain::Land
            && edge_facts
                .bridge()
                .land_arrives_embarked(unit.embarked, super::is_water(edge_facts.destination));
        Some((cost, embarked))
    }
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

pub(crate) fn stock_route_has_moved(rules: &Ruleset, facts: Facts<'_>, id: UnitId) -> bool {
    if let Some(group) = tactics::active_escort(rules, facts.game, id) {
        return group.has_moved(rules, facts.game);
    }
    facts.owned_unit(id).is_some_and(|unit| {
        tactics::escort_movement_marked(facts.game, id)
            || movement_start(rules, facts.game, id, unit).is_some_and(|full| unit.movement < full)
    })
}

pub(crate) fn stock_route_controlled(
    rules: &Ruleset,
    facts: Facts<'_>,
    published: bool,
    members: &[(UnitId, Unit)],
    target: (PlotId, Option<PlotId>),
    arrival: Option<u8>,
) -> bool {
    stock_route_controller(rules, facts.game, members, arrival).is_some_and(
        |(id, mover, domain)| {
            stock_fact_zone_of_control(rules, facts, published, (id, mover), target, domain)
        },
    )
}

/// Operation reachability uses live defensive districts and visible combat projectors.
pub(crate) fn stock_operation_route_controlled(
    rules: &Ruleset,
    game: &Game,
    members: &[(UnitId, Unit)],
    plot: PlotId,
) -> bool {
    stock_route_controller(rules, game, members, None).is_some_and(|(id, mover, domain)| {
        stock_truth_zone_of_control(rules, game, (id, mover), (plot, None), domain, |source| {
            crate::visibility::unit_visible(rules, game, mover.owner, source)
        })
    })
}

fn stock_route_controller<'a>(
    rules: &Ruleset,
    game: &Game,
    members: &'a [(UnitId, Unit)],
    arrival: Option<u8>,
) -> Option<(UnitId, &'a Unit, Domain)> {
    let id = members[0].0;
    if formation_ignores_zone_of_control(rules, game, id) {
        return None;
    }
    let first = control_member(game, id);
    let (_, mover) = members.iter().find(|(id, _)| *id == first)?;
    let domain = stock_control_domain(
        rules,
        members.iter().enumerate().map(|(index, (_, unit))| {
            let embarked = arrival.map_or(unit.embarked, |bits| bits & (1 << index) != 0);
            (unit, embarked)
        }),
    )?;
    Some((first, mover, domain))
}

fn fact_embarked_after(rules: &Ruleset, facts: Facts<'_>, unit: &Unit, to: PlotId) -> Option<bool> {
    let definition = rules.units.get_kind(&unit.kind)?;
    fact_embarked_after_for_domain(rules, facts, unit, definition.domain, to)
}

fn fact_embarked_after_for_domain(
    rules: &Ruleset,
    facts: Facts<'_>,
    unit: &Unit,
    domain: Domain,
    to: PlotId,
) -> Option<bool> {
    let water = super::is_water(facts.tile(to)?);
    Some(
        domain == Domain::Land
            && facts
                .bridge_step(rules, unit.plot, to)
                .land_arrives_embarked(unit.embarked, water),
    )
}

pub(crate) fn fact_affordability(
    rules: &Ruleset,
    facts: Facts<'_>,
    published: bool,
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
        published,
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
        !ordinary_move_stopped(self.rules, self.facts.game, self.id)
            && !super::remaining_movement(self.rules, self.facts.game, self.id).is_empty()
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
        cost_profile: &OnceCell<Option<StepCostProfile>>,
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
                            .get_kind(&unit.kind)
                            .is_some_and(|definition| definition.domain == Domain::Land)
                    || crate::unit_orders::route_definition(self.rules, unit).is_none_or(|def| {
                        self.facts.cliff(self.rules, unit, to)
                            || self.facts.tile(to).is_some_and(|tile| {
                                let bridge = self.facts.bridge_step(self.rules, unit.plot, to);
                                !fact_member_landing(
                                    self.rules,
                                    self.facts,
                                    (member, unit, def),
                                    (to, tile, bridge),
                                    (self.published, RouteLanding::Move),
                                    || self.facts.capabilities(self.rules, member),
                                    &occupants,
                                )
                                .can_stop()
                            })
                    })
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
        cost_profile: Option<&OnceCell<Option<StepCostProfile>>>,
    ) -> StepAssessment {
        let current = self.facts.visible(self.unit.plot) && self.facts.visible(to);
        let stock = self.rules.id == STOCK_RULESET_ID;
        let quote_control = quote_remaining && !stock;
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
            let read_profile = || StepCostProfile::read(self.rules, self.facts.game, member);
            let single_edge_profile;
            let profile = if let Some(profile) = cost_profile.filter(|_| member == self.id) {
                profile.get_or_init(read_profile).as_ref()?
            } else {
                single_edge_profile = read_profile()?;
                &single_edge_profile
            };
            let mut cost = fact_step_cost_with_profile(
                self.rules,
                self.facts,
                (member, unit, profile),
                to,
                adjacent,
                || tunnel,
            )?;
            if quote_control && profile.base.affected_by_zone_of_control {
                cost.stop |= self
                    .facts
                    .tile(to)
                    .and_then(|tile| {
                        let definition = self.rules.units.get_kind(&unit.kind)?;
                        let bridge = self.facts.bridge_step(self.rules, unit.plot, to);
                        ZoneOfControlTarget::target(
                            definition,
                            unit,
                            super::is_water(tile)
                                && (!profile.base.land_transition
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
        let mut combined = if complete {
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
        if stock
            && quote_remaining
            && !formation_ignores_zone_of_control(self.rules, self.facts.game, self.id)
            && let Some(cost) = combined.as_mut()
            && let Some(mover) = own_unit(control_member(self.facts.game, self.id))
            && let Some(domain) = current_control_domain(self.rules, self.facts.game, self.id)
        {
            cost.stop = stock_fact_zone_of_control(
                self.rules,
                self.facts,
                self.published,
                (self.id, mover),
                (to, Some(to)),
                domain,
            );
        }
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
            let can_attack = self
                .members()
                .filter_map(&own_unit)
                .any(|unit| member_can_attack(self.rules, unit));
            combined = combined.map(|cost| cost.stock_settlement(budget, can_attack));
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
                        let cap =
                            fact_transition_cap(self.rules, self.facts, id, unit, to, embarked);
                        let budget = unit.movement.with_whole_bonus(delta);
                        super::effective_personal_movement(
                            self.rules,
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
            if self.rules.id == STOCK_RULESET_ID {
                combined = combined
                    .map(|cost| cost.stock_settlement(budget, member_can_attack(self.rules, unit)));
            }
            result = result.and(personal_step_affordability(
                self.rules,
                self.facts.game,
                id,
                combined,
                budget,
                full.map(|allowance| allowance.with_whole_bonus(delta)),
            ));
            if id == self.id {
                let cap = if stock && quote_remaining {
                    fact_embarked_after(self.rules, self.facts, unit, to).and_then(|embarked| {
                        fact_transition_cap(self.rules, self.facts, id, unit, to, embarked)
                    })
                } else {
                    None
                };
                remaining = combined.map(|cost| cost.remaining_after_cap(budget, cap));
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
                        && (super::terrain_entry_allowed_with_naval_access(
                            self.rules,
                            &caps,
                            tile,
                            caps.domain == Domain::Sea
                                && !super::is_water(tile)
                                && self.facts.naval_access(self.rules, plot),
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
