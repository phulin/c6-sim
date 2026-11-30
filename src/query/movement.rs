//! Movement costs from owned unit abilities and the facts of a single step.
use super::{Entry, EntryKnowledge, EntryOptions, Landing};
use crate::model::DistrictKind;
use crate::{
    MovementPoints, RouteTier,
    engine::AttackTarget,
    geography::NaturalWonder,
    hex::{HexGeometry, MovementEdgeSlot, TileMovement},
    ids::{PlayerId, PlotId, ReligionId, UnitId},
    model::{Feature, Game, Plot, Terrain, Unit},
    rules::{Domain, Ruleset, UnitClass, UnitDef, compiled_units::UnitKind},
    tactics::{self, PromotionId},
    visibility::intelligence::PlayerEntityKnowledge,
};
use serde::{Deserialize, Serialize};
use std::{cell::OnceCell, cmp::Reverse};

mod crossing;
use crossing::{LiveCrossing, PhysicalCrossing};
pub(crate) mod observed;
pub(crate) use observed::Navigation;
use observed::{Facts, Occupant};
mod transit;
pub(crate) use transit::{
    PreparedTransit, RoutePassage, RouteTransitRoster, StockRouteStep, TransitBudget,
    TransitWaypoint, prepare_stock_route_return, prepare_stock_route_step, prepare_transit,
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
    let definition = rules.units.get(unit.kind)?;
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
            let ignores_shore_surcharge = unit.kind == UnitKind::Redcoat;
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
    _rules: &Ruleset,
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
        || {
            matches!(
                unit.kind,
                UnitKind::VikingLongship
                    | UnitKind::WarCart
                    | UnitKind::Keshig
                    | UnitKind::MaryannuChariotArcher
                    | UnitKind::SakaHorseArcher
                    | UnitKind::BarbarianHorseArcher
            )
        }
}

fn formation_ignores_zone_of_control(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    tactics::movement_participants(game, id).any(|member| {
        game.units.get(member).is_some_and(|unit| {
            rules.units.get(unit.kind).is_some_and(|definition| {
                ignores_zone_of_control(rules, game, member, unit, definition)
            })
        })
    })
}

#[derive(Clone, Copy)]
struct StepTerrain<'a> {
    from: &'a Plot,
    to: &'a Plot,
    tiles: [TileMovement; 2],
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
        kind: UnitKind,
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

fn stock_unit_projects(kind: UnitKind, class: UnitClass) -> bool {
    match class {
        UnitClass::Melee
        | UnitClass::AntiCavalry
        | UnitClass::LightCavalry
        | UnitClass::HeavyCavalry
        | UnitClass::NavalMelee
        | UnitClass::NavalRanged
        | UnitClass::NavalCarrier
        | UnitClass::GiantDeathRobot => true,
        UnitClass::Recon => matches!(
            kind,
            UnitKind::Scout | UnitKind::Okihtcitaw | UnitKind::Highlander
        ),
        UnitClass::NavalRaider => matches!(
            kind,
            UnitKind::Privateer | UnitKind::SeaDog | UnitKind::BarbaryCorsair
        ),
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
    if game.board.get(to).is_none() {
        return false;
    }
    let geometry = game.board.geometry();
    let sources = game.units.adjacent_occupied_mask(geometry, to);
    if sources == 0 {
        return false;
    }
    let mut buffer = [PlotId(0); 6];
    geometry
        .neighbors_into(to, &mut buffer)
        .iter()
        .enumerate()
        .filter_map(|(index, plot)| (sources & (1 << index) != 0).then_some(plot))
        .flat_map(|&plot| game.units.units_at(plot))
        .any(|(id, unit)| {
            unit.owner != owner
                && unit.hp > 0
                && game.board.get(unit.plot).is_some()
                && rules.units.get(unit.kind).is_some_and(|definition| {
                    target.source_projects(
                        definition,
                        unit.promotions.contains_id(PromotionId::Suppression),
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
    can_attack_with_definition(unit, rules.units.get(unit.kind))
}

fn can_attack_with_definition(unit: &Unit, definition: Option<&UnitDef>) -> bool {
    !matches!(unit.kind, UnitKind::Missionary | UnitKind::Guru)
        && definition.is_some_and(|definition| {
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
        && rules.units.get(mover.kind).is_some_and(|attacker| {
            rules.units.get(*kind).is_some_and(|defender| {
                defender.domain != Domain::Air
                    && (attacker.domain == Domain::Sea
                        || !embarked && defender.domain != Domain::Sea)
                    && (!facts.deck(rules, plot)
                        || (attacker.domain == Domain::Land)
                            == crate::bridges::deck_unit(rules, *kind, embarked))
                    && match defender.class {
                        UnitClass::Religious => false,
                        UnitClass::Civilian => {
                            attacker.domain == Domain::Sea
                                && embarked
                                && tactics::capturable_civilian_kind(rules, *kind)
                        }
                        _ => true,
                    }
            })
        })
}

pub(crate) fn ordinary_move_stopped(_rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    tactics::moved_into_zone_of_control(game, id)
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
        match rules.units.get(member.kind)?.domain {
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
    let definition = rules.units.get(mover.kind)?;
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
    mut projects: impl FnMut(PlotId, u8) -> bool,
    open: impl FnOnce() -> bool,
) -> bool {
    let mut neighbors = [PlotId(0); 6];
    let mut controlled = false;
    for (index, &plot) in geometry
        .neighbors_into(to, &mut neighbors)
        .iter()
        .enumerate()
    {
        if projects(plot, 1 << index) {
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
    let sources = target.map_or(0, |_| game.units.adjacent_occupied_mask(geometry, to));
    let projects_from_unit = |plot| {
        target.is_some_and(|target| {
            (!game.board.is_river_crossing(plot, to)
                || game.board.get(plot).is_some_and(|tile| tile.city.is_some()))
                && game.units.units_at(plot).any(|(id, unit)| {
                    unit.owner != owner
                        && unit.hp > 0
                        && rules.units.get(unit.kind).is_some_and(|source| {
                            target.stock_source_projects(
                                unit.kind,
                                source,
                                unit.promotions.contains_id(PromotionId::Suppression),
                                unit.embarked,
                                || super::at_war(game, owner, unit.owner),
                                |faith| religious_hostility(unit.religion, faith),
                            )
                        })
                        && include(id)
                })
        })
    };
    projectors_on_adjacent_plots(
        geometry,
        (to, exception),
        |plot, bit| {
            enemy_defensible_district(rules, game, owner, plot)
                || sources & bit != 0 && projects_from_unit(plot)
        },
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
        let Some(definition) = rules.units.get(mover.kind) else {
            return false;
        };
        game.units.units_at(to).any(|(other, unit)| {
            if other == member
                || unit.hp <= 0
                || unit.kind == UnitKind::Spy
                || crate::trade::is_trader(unit.kind)
            {
                return false;
            }
            let Some(other_definition) = rules.units.get(unit.kind) else {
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
    if formation_in_zone_of_control(rules, game, id) {
        tactics::set_zone_of_control_stop(game, id, true);
    }
}

pub(crate) fn recheck_zone_of_control_after_unit_loss(
    rules: &Ruleset,
    game: &mut Game,
    lost: &Unit,
) {
    if lost.kind == UnitKind::Spy || crate::trade::is_trader(lost.kind) {
        return;
    }
    let layer = |unit: &Unit| {
        rules.units.get(unit.kind).map(|definition| {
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
    land_route_cost(TileMovement::new(from), TileMovement::new(to), river)
}

fn land_route_cost(from: TileMovement, to: TileMovement, river: bool) -> Option<MovementPoints> {
    if from.water() || to.water() {
        return None;
    }
    // Both land routes must support a bridge to bypass the crossing and terrain costs.
    if river && from.route.min(to.route) < RouteTier::Classical {
        return None;
    }
    from.route.edge_cost(to.route, river)
}

/// The bridge's route is usable by Land units approaching or departing on land.
pub(crate) fn golden_gate_route_cost(
    from: &Plot,
    to: &Plot,
    bridge: crate::bridges::Step,
) -> Option<MovementPoints> {
    stock_bridge_route_cost(TileMovement::new(from), TileMovement::new(to), bridge)
}

fn stock_bridge_route_cost(
    from: TileMovement,
    to: TileMovement,
    bridge: crate::bridges::Step,
) -> Option<MovementPoints> {
    if from.water() && !bridge.stock_source() || to.water() && !bridge.stock_destination() {
        return None;
    }
    from.route.edge_cost(to.route, false)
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
    Formation { escort_mobility: bool },
}

impl StepPricing {
    fn for_unit(rules: &Ruleset, game: &Game, id: UnitId) -> Self {
        if tactics::is_escorted(game, id) {
            Self::Formation {
                escort_mobility: tactics::grants_escort_movement(rules, game, id),
            }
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
        Self(match unit.kind {
            UnitKind::OromoCavalry | UnitKind::Khevsur => Self::HILLS,
            UnitKind::NgaoMbeba => Self::WOODS,
            UnitKind::Helicopter => Self::HELICOPTER,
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
        let discounts = if matches!(pricing, StepPricing::Individual) && surcharges[..3] == [0; 3] {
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
                StepPricing::Formation {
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
    let [from, to] = step.tiles;
    let (from_water, to_water) =
        step.bridge
            .cliff_surfaces(unit.embarked, from.water(), to.water());
    let stock_bridge = step.bridge.stock();
    let transition = base.land_transition && !stock_bridge && from_water != to_water;
    let stock_formation = matches!(pricing, StepPricing::Formation { .. });
    let to_city_center = step.to.city.is_some();
    let from_city_center = step.from.city.is_some();
    let river = step.river_crossing
        && !stock_bridge
        && !from_city_center
        && !to_city_center
        && (!stock_formation || !from_water && !to_water);
    let mut stock_price = None;
    let price = if base.naval {
        MovementPoints::ONE
    } else if step.bridge.directional_connection(unit.embarked) {
        let route = |tile: TileMovement| {
            if tile.water() {
                RouteTier::Modern
            } else {
                tile.route
            }
        };
        route(from)
            .edge_cost(route(to), river)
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
            StepPricing::Formation { .. } => {
                let phases =
                    StockEdgePrice::new(unit, profile, step, false, shore_discount, pricing);
                stock_price = Some(phases);
                phases.price()
            }
            StepPricing::Individual if directional_cost != Some(MovementPoints::ZERO) => {
                StockEdgePrice::new(unit, profile, step, false, shore_discount, pricing).price()
            }
            _ => directional_cost.unwrap_or_else(|| {
                MovementPoints::from_whole(if step.embark_facility { 1 } else { 3 })
            }),
        }
    } else if !stock_bridge && (from_water || to_water) {
        MovementPoints::ONE
    } else if let Some(cost) = if stock_bridge {
        stock_bridge_route_cost(from, to, step.bridge)
    } else {
        land_route_cost(from, to, river)
    } {
        cost
    } else if stock_formation {
        let phases = StockEdgePrice::new(unit, profile, step, river, None, pricing);
        stock_price = Some(phases);
        phases.price()
    } else if matches!(pricing, StepPricing::Individual)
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
    let crossing = LiveCrossing::new(rules, game, unit.plot, to);
    let mut cost = member_cost(&crossing, id, EntryOptions::default())?.0;
    for peer in tactics::movement_participants(game, id).skip(1) {
        cost = cost.combine(member_cost(&crossing, peer, EntryOptions::default())?.0);
    }
    let mut cost = cost
        .with_tunnel()
        .ok_or("known tunnel route is obstructed")?;
    if stock_step_zoc(rules, game, id, to, to) {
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
    let crossing = LiveCrossing::new(rules, game, game.units.get(id)?.plot, to);
    let cost = |id| {
        let unit = game.units.get(id)?;
        let definition = rules.units.get(unit.kind)?;
        let profile = StepCostProfile::read(rules, game, id)?;
        let other;
        let crossing = if unit.plot == crossing.physical.from {
            &crossing
        } else {
            other = LiveCrossing::new(rules, game, unit.plot, to);
            &other
        };
        let step = crossing.terrain(definition.domain).ok()?;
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
    let step = LiveCrossing::new(rules, game, unit.plot, to)
        .terrain(capabilities.domain)
        .ok()?;
    step.direct_entry_allowed(&capabilities, unit)
        .then(|| step_cost(unit, &profile, &step, StepPricing::Individual, false).price)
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
    let Some(definition) = rules.units.get(unit.kind) else {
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
    let layer = super::OccupancyLayer::for_definition(unit.kind, definition, unit.embarked);
    let mut buffer = [PlotId(0); 6];
    let adjacent = game.board.neighbors_into(to, &mut buffer);
    adjacent
        .iter()
        .any(|&plot| enemy_defensible_district(rules, game, unit.owner, plot))
        || adjacent
            .iter()
            .flat_map(|&plot| game.units.units_at(plot))
            .any(|(id, other)| {
                other.owner != unit.owner
                    && other.hp > 0
                    && religious_hostility(other.religion, faith)
                    && rules.units.get(other.kind).is_some_and(|source| {
                        source.domain == domain
                            && super::OccupancyLayer::for_definition(
                                other.kind,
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
    if tile.city.is_some() {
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
        let Some(layer) = rules.stock_unit_location_layer(*mover) else {
            return;
        };
        // A Spy's team-only visibility still excludes it during a checked step.
        if resident.kind == UnitKind::Spy
            || rules.stock_unit_location_layer(resident.kind) != Some(layer)
        {
            return;
        }
        let Some(definition) = rules.units.get(resident.kind) else {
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
        id,
        (&LiveCrossing::new(rules, game, unit.plot, to), to),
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
    let stock_formation = group.is_some();
    let crossing = LiveCrossing::new(rules, game, unit.plot, to);
    let observed_tunnel = crossing.known_tunnel(unit.owner);
    if !crossing.adjacent() && !observed_tunnel {
        return Err("destination is neither adjacent nor a known tunnel exit".into());
    }
    if !crossing.adjacent() {
        for member in tactics::movement_participants(game, id) {
            let participant = game.units.get(member).ok_or("missing escort")?;
            if !rules
                .units
                .get(participant.kind)
                .is_some_and(|def| def.domain == Domain::Land)
            {
                return Err("tunnel traversal requires a land unit and a known exit".into());
            }
        }
    }
    if !visible {
        for member in tactics::movement_participants(game, id) {
            let member_unit = game.units.get(member).ok_or("missing escort")?;
            if !stock_formation && member_unit.movement.is_empty()
                || !crossing.adjacent() && !observed_tunnel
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
                            .is_some_and(|k| crate::canals::is_panama(rules, *k)),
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
    match resolve_step(id, (&crossing, destination), entry, group) {
        Ok(plan) => Ok(plan),
        Err(_) if !visible || observed_tunnel && !crossing.live_tunnel() => {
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
    id: UnitId,
    (crossing, destination): (&LiveCrossing<'_, '_>, PlotId),
    entry: EntryOptions<'_>,
    group: Option<tactics::EscortGroup<'_>>,
) -> Result<StepPlan, String> {
    let game = crossing.game;
    let (mut cost, mut hidden_block) = member_cost(crossing, id, entry)?;
    for peer in tactics::movement_participants(game, id).skip(1) {
        let (peer_cost, peer_block) = member_cost(crossing, peer, entry)?;
        cost = cost.combine(peer_cost);
        hidden_block |= peer_block;
    }
    let plan = settle_step_cost(id, (crossing, destination), cost, group)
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
    id: UnitId,
    (crossing, destination): (&LiveCrossing<'_, '_>, PlotId),
    cost: StepCost,
    group: Option<tactics::EscortGroup<'_>>,
) -> Result<StepPlan, StepSettlementError> {
    use StepSettlementError::{Obstructed, Unaffordable};
    let (rules, game, to) = (crossing.rules, crossing.game, crossing.to());
    let mut cost = cost
        .with_tunnel()
        .ok_or(Obstructed("known tunnel route is obstructed"))?;
    let mut arrived = [None; 3];
    if let Some(group) = group {
        for (index, member) in group.members().enumerate() {
            let unit = game.units.get(member).unwrap();
            arrived[index] = Some((member, unit, crossing.arrives_embarked(unit)));
        }
        let (_, anchor, embarked) = arrived[0].unwrap();
        if !tactics::compatible_escort_members(
            rules,
            anchor,
            embarked,
            arrived[1..]
                .iter()
                .flatten()
                .map(|&(_, unit, embarked)| (unit, embarked)),
        ) {
            return Err(Obstructed("destination would break the escort formation"));
        }
    }

    let stock_group = group;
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
    if stock_step_zoc(rules, game, id, to, destination) {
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
        if let Some(&(_, _, embarked)) = arrived
            .iter()
            .flatten()
            .find(|(member, _, _)| *member == id)
        {
            Ok(charged_step(rules, game, id, unit, to, cost, embarked))
        } else {
            member_step(rules, game, id, unit, crossing, cost).map_err(Unaffordable)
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
    crossing: &LiveCrossing<'_, '_>,
    cost: StepCost,
) -> Result<MemberStep, &'static str> {
    if unit.movement.is_empty() {
        return Err("movement participant has no movement");
    }
    let to = crossing.to();
    let delta = emergency_movement_delta(game, unit, to);
    let budget = unit.movement.with_whole_bonus(delta);
    let allowance =
        movement_start(rules, game, id, unit).map(|allowance| allowance.with_whole_bonus(delta));
    if personal_step_affordability(rules, game, id, Some(cost), budget, allowance)
        != Affordability::Affordable
    {
        return Err("insufficient movement for terrain");
    }
    let embarked = crossing.arrives_embarked(unit);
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
    unit.movement_start
        .or_else(|| { super::unescorted_unit_stats(rules, game, id) }.map(|stats| stats.movement))
}

fn charged_step(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    to: PlotId,
    cost: StepCost,
    embarked: bool,
) -> MemberStep {
    let delta = emergency_movement_delta(game, unit, to);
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
    if unit.embarked == embarked {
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
    let crossing = LiveCrossing::new(rules, game, unit.plot, to);
    let profile = StepCostProfile::read(rules, game, id)?;
    let (cost, entry) = member_cost_with_profile(
        &crossing,
        (id, unit, &profile),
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
    let stock_stop = stock_step_zoc(rules, game, id, to, to);
    if stock_stop {
        cost.stop = true;
        cost = cost.stock_settlement(unit.movement, member_can_attack(rules, unit));
    }
    let mut step = member_step(rules, game, id, unit, &crossing, cost).ok()?;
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
    let Some(def) = rules.units.get(unit.kind) else {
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

pub(crate) fn ignores_closed_borders(kind: UnitKind, class: UnitClass) -> bool {
    kind == UnitKind::RockBand || class == UnitClass::Religious && kind != UnitKind::Inquisitor
}

pub(crate) fn unit_ignores_closed_borders(
    rules: &Ruleset,
    game: &Game,
    unit: &Unit,
    class: UnitClass,
) -> bool {
    ignores_closed_borders(unit.kind, class)
        || unit.kind == UnitKind::Archaeologist
            && crate::ordinary_content::archaeologist_open_borders(rules, game, unit.owner)
}

fn member_cost(
    crossing: &LiveCrossing<'_, '_>,
    id: UnitId,
    mut options: EntryOptions<'_>,
) -> Result<(StepCost, bool), String> {
    let unit = crossing.game.units.get(id).ok_or("unknown unit")?;
    let profile = StepCostProfile::read(crossing.rules, crossing.game, id)
        .ok_or("unknown movement capabilities")?;
    options.formation_capture = true;
    let (cost, entry) = member_cost_with_profile(crossing, (id, unit, &profile), options)?;
    match entry {
        Entry::Known(landing) if landing.can_stop() => Ok((cost, false)),
        Entry::HiddenBlock => Ok((cost, true)),
        _ => Err("destination is impassable, closed, or occupied".into()),
    }
}

fn member_cost_with_profile(
    crossing: &LiveCrossing<'_, '_>,
    (id, unit, profile): (UnitId, &Unit, &StepCostProfile),
    options: EntryOptions<'_>,
) -> Result<(StepCost, Entry), String> {
    let (rules, game) = (crossing.rules, crossing.game);
    let definition = rules.units.get(unit.kind).ok_or("unknown unit kind")?;
    let other;
    let crossing = if unit.plot == crossing.physical.from {
        crossing
    } else {
        // Diagnostic cost queries can inspect an authored, separated formation.
        other = LiveCrossing::new(rules, game, unit.plot, crossing.to());
        &other
    };
    let to = crossing.to();
    let adjacent = crossing.adjacent();
    if !adjacent && (definition.domain != Domain::Land || !crossing.known_tunnel(unit.owner)) {
        return Err("destination is not adjacent".into());
    }
    let entry = super::assess_entry_for(rules, game, id, unit, to, options);
    if entry == Entry::Known(Landing::Blocked) {
        return Err("destination is impassable, closed, or occupied".into());
    }
    let step = crossing.terrain(definition.domain)?;

    Ok((
        {
            let pricing = StepPricing::for_unit(rules, game, id);
            let mut ordinary = step_cost(unit, profile, &step, pricing, false);
            let formation = matches!(pricing, StepPricing::Formation { .. });
            let knows_tunnel = definition.domain == Domain::Land
                && (!adjacent || formation || ordinary.price > MovementPoints::from_whole(2))
                && crossing.known_tunnel(unit.owner);
            if adjacent && formation {
                ordinary.adjacent_tunnel_operational = knows_tunnel.then(|| crossing.live_tunnel());
                ordinary
            } else if (!adjacent || ordinary.price > MovementPoints::from_whole(2)) && knows_tunnel
            {
                if !crossing.live_tunnel() {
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
    _rules: &Ruleset,
    game: &Game,
    id: UnitId,
    cost: Option<StepCost>,
    remaining: MovementPoints,
    allowance: Option<MovementPoints>,
) -> Affordability {
    {
        let has_moved = tactics::escort_movement_marked(game, id)
            || allowance.is_some_and(|full| remaining < full);
        formation_affordability(cost, remaining, has_moved)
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
    let knowledge = facts.published_units(published);
    // A current sighting can still refer to a unit's last published plot.
    let sources = target.map_or(0, |_| match knowledge {
        Some(_) => u8::MAX,
        None => facts.game.units.adjacent_occupied_mask(geometry, to),
    });
    let projects_from_unit = |plot| {
        target.is_some_and(|target| {
            let projects = |unit: Occupant<'_>| {
                unit.owner != facts.actor()
                    && unit.hp > 0
                    && (!facts.river(plot, to)
                        || facts.tile(plot).is_some_and(|tile| tile.city.is_some()))
                    && rules
                        .units
                        .get(*unit.kind)
                        .is_some_and(|definition| facts.projects_zoc(unit, definition, target))
            };
            if let Some(knowledge) = knowledge {
                return knowledge
                    .current_units_at(plot)
                    .map(Occupant::from)
                    .any(projects);
            }
            facts.units_at_with_publication(rules, plot, false, projects)
        })
    };
    projectors_on_adjacent_plots(
        geometry,
        (to, exception),
        |plot, bit| {
            facts.visible(plot)
                && (enemy_defensible_district(rules, facts.game, mover.owner, plot)
                    || sources & bit != 0 && projects_from_unit(plot))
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
                let Some(definition) = rules.units.get(unit.kind) else {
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
    edge: &RouteEdgeFacts<'a, '_>,
    (id, unit, def): (UnitId, &Unit, &UnitDef),
    (publication, mode): (
        impl FnOnce() -> Option<&'a PlayerEntityKnowledge>,
        RouteLanding,
    ),
    capabilities: impl FnOnce() -> Option<super::MovementCapabilities>,
    arrives_embarked: impl Fn() -> bool,
    occupants: impl FnOnce(&mut OccupantTest<'a, '_>) -> bool,
) -> Landing {
    let (rules, facts, plot, tile) = (edge.rules, edge.facts, edge.physical.to, edge.destination);
    let operation = matches!(mode, RouteLanding::OperationReachability { .. });
    let assault = matches!(
        mode,
        RouteLanding::Attack | RouteLanding::OperationReachability { assault: true }
    );
    let defensive_district = if operation {
        stock_enemy_defensive_district(rules, facts.game, facts.actor(), plot, tile)
    } else if edge.actual_terrain {
        facts.stock_enemy_defensive_district(rules, plot)
    } else if tile.district.is_some() && edge.visible() {
        stock_enemy_defensive_district(rules, facts.game, facts.actor(), plot, tile)
    } else {
        None
    };
    if defensive_district.is_some_and(|district| {
        !assault && mode != RouteLanding::AttackPlacement
            || mode == RouteLanding::AttackPlacement && !garrison_depleted(district)
            || !may_enter_defensive_district(rules, facts.game, id, unit, def)
    }) {
        return Landing::Blocked;
    }
    let water = edge.destination_movement.water();
    let bridge = edge.bridge();
    // Ordinary land entry only needs capabilities for an Archaeologist's
    // closed-border exception.
    let caps = (def.domain == Domain::Sea
        || water
        || bridge.stock_source()
        || tile.terrain == Terrain::Mountain
        || unit.kind == UnitKind::Archaeologist)
        .then(capabilities)
        .flatten();
    if !assault
        && tile.district.is_some()
        && (operation || edge.visible())
        && stock_neutral_defensive_district_blocks_entry(
            rules,
            facts.game,
            facts.actor(),
            plot,
            tile,
        )
        || def.domain == Domain::Land
            && !water
            && !bridge.dry_exit_allowed(caps.is_some_and(|caps| caps.can_embark), unit.embarked)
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
    if !operation && !edge.visible() {
        return Landing::Open;
    }
    if edge
        .wonder()
        .is_some_and(|wonder| !crate::geography::definition(wonder).passable)
        || !assault
            && if operation {
                tile.city
                    .and_then(|id| facts.game.cities.get(id))
                    .is_some_and(|city| city.plot == plot && city.owner != unit.owner)
            } else {
                facts.visible_foreign_city(plot, publication())
            }
        || !facts.territorial_entry_with_class(
            rules,
            unit.kind,
            || Some(def.class),
            caps.as_ref(),
            tile.owner,
        )
    {
        return Landing::Blocked;
    }
    if assault {
        return Landing::StopOnly;
    }
    let arriving = OnceCell::new();
    let placement = || {
        *arriving.get_or_init(|| {
            let embarked = arrives_embarked();
            let mover = super::OccupancyLayer::new(def.domain, def.class, embarked);
            let arriving_on_deck = def.domain == Domain::Land && !embarked;
            let deck = if operation {
                crate::bridges::deck(rules, facts.game, plot)
            } else if !edge.actual_terrain {
                facts.deck_on(rules, plot, tile)
            } else {
                facts.deck(rules, plot)
            };
            (mover, embarked, deck.then_some(arriving_on_deck))
        })
    };
    let mut landing = Landing::Open;
    if (!operation || edge.visible())
        && facts.visible_people_at(plot, |person| {
            let (mover, _, surface) = placement();
            landing = landing.combine(person.landing(
                mover,
                def,
                unit.owner,
                surface,
                facts.at_war(person.owner),
            ));
            landing == Landing::Blocked
        })
    {
        return Landing::Blocked;
    }
    let mut enemy = None;
    occupants(&mut |other| {
        if other.id == id {
            return false;
        }
        let friendly = other.owner == facts.actor();
        let hostile = !friendly && facts.at_war(other.owner);
        if defensive_district.is_some() && hostile && other.hp > 0 {
            other.consider_attack_placement_enemy(rules, facts.game, plot, &unit.kind, &mut enemy);
        }
        if *other.kind == UnitKind::Spy {
            return false;
        }
        let (mover, embarked, surface) = placement();
        if surface.is_some_and(|land| {
            land != crate::bridges::deck_unit(rules, *other.kind, other.embarked)
        }) {
            return false;
        }
        let hostile_entry = hostile
            && (tactics::hostile_entry_allowed_on_surface(
                rules,
                unit,
                embarked,
                (*other.kind, other.embarked),
            ) || (!unit.embarked || !embarked)
                && other.grounded_at_airfield
                && !water
                && crate::air::blocking_surface_unit(rules, unit.kind)
                || tactics::stock_escort_can_enter_civilian_tile(
                    rules,
                    facts.game,
                    id,
                    (unit.embarked, embarked),
                    (*other.kind, other.embarked),
                ));
        landing = landing.combine(super::occupancy_landing(
            mover,
            super::OccupancyLayer::for_unit_kind(rules, other.kind, other.embarked),
            friendly,
            hostile,
            hostile_entry,
            false,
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

fn price_step<'a>(
    unit: &Unit,
    profile: &StepCostProfile,
    adjacent: bool,
    tunnel: impl Fn() -> bool,
    terrain: impl FnOnce() -> Option<StepTerrain<'a>>,
    pricing: impl FnOnce() -> StepPricing,
) -> Option<StepCost> {
    if !adjacent && tunnel() {
        return Some(StepCost::tunnel(false));
    }
    let step = terrain()?;
    let pricing = pricing();
    let mut ordinary = step_cost(unit, profile, &step, pricing, false);
    if adjacent && matches!(pricing, StepPricing::Formation { .. }) {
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
    step.direct_entry_allowed(&capabilities, unit)
        .then(|| step_cost(unit, &profile, &step, StepPricing::Individual, false).price)
}

fn fact_step_terrain<'a>(
    rules: &Ruleset,
    facts: Facts<'a>,
    unit: &Unit,
    to: PlotId,
    profile: &MovementCostProfile,
) -> Option<StepTerrain<'a>> {
    let from = facts.tile(unit.plot)?;
    let destination = facts.tile(to)?;
    Some(StepTerrain {
        from,
        to: destination,
        tiles: [TileMovement::new(from), TileMovement::new(destination)],
        river_crossing: facts.game.board.is_river_crossing(unit.plot, to),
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
    pub slot: Option<MovementEdgeSlot>,
    pub tunnel: bool,
}

impl RouteEdge {
    pub(crate) fn adjacent(self) -> bool {
        self.slot.is_some()
    }
}

fn surfaces_can_differ(from: Option<TileMovement>, to: Option<TileMovement>) -> bool {
    from.is_some_and(TileMovement::water) != to.is_some_and(TileMovement::water)
        || from.is_some_and(TileMovement::bridge_site)
        || to.is_some_and(TileMovement::bridge_site)
}

/// Plot facts shared by all visits to a plot during one route search.
#[derive(Clone, Copy)]
pub(crate) struct RouteTileFacts<'a> {
    pub(crate) tile: &'a Plot,
    pub(crate) movement: TileMovement,
    pub(crate) visible: bool,
    wonder: Option<NaturalWonder>,
    actual_wonder: Option<NaturalWonder>,
    pub(crate) movement_bonus: i32,
}

impl<'a> RouteTileFacts<'a> {
    pub(crate) fn read(facts: Facts<'a>, plot: PlotId, actual: bool) -> Option<Self> {
        let board = &facts.game.board;
        let (tile, movement, actual_wonder) = if actual {
            let tile = board.get(plot)?;
            let wonder =
                crate::geography::natural_wonder_at(facts.game, plot).map(|(_, kind)| kind);
            (tile, board.movement_tile(plot, tile), wonder)
        } else {
            let tile = facts.tile(plot)?;
            (tile, TileMovement::new(tile), None)
        };
        let movement_bonus = if facts.game.systems.congress.competitions.is_empty() {
            0
        } else {
            facts.movement_bonus(facts.actor(), tile)
        };
        Some(Self {
            tile,
            movement,
            visible: facts.visible(plot),
            wonder: facts.wonder(plot),
            actual_wonder,
            movement_bonus,
        })
    }

    pub(crate) fn passable_wonder(self) -> bool {
        self.actual_wonder
            .is_none_or(|wonder| crate::geography::definition(wonder).passable)
    }
}

/// Disclosed terrain shared by the projected members traversing one route edge.
pub(crate) struct RouteEdgeFacts<'a, 'r> {
    rules: &'r Ruleset,
    facts: Facts<'a>,
    physical: PhysicalCrossing,
    destination: &'a Plot,
    destination_movement: TileMovement,
    actual_terrain: bool,
    operation_placement: bool,
    actual_wonder: Option<NaturalWonder>,
    source: Option<(&'a Plot, TileMovement)>,
    bridge: OnceCell<crate::bridges::Step>,
    visible: OnceCell<bool>,
    wonder: OnceCell<Option<NaturalWonder>>,
    cliff: OnceCell<bool>,
    facility: OnceCell<bool>,
}

impl<'a, 'r> RouteEdgeFacts<'a, 'r> {
    pub(crate) fn new(
        rules: &'r Ruleset,
        facts: Facts<'a>,
        (from, source): (PlotId, Option<(&'a Plot, TileMovement)>),
        route: RouteEdge,
        destination: &'a Plot,
    ) -> Self {
        Self {
            rules,
            facts,
            physical: PhysicalCrossing::new(from, route.to, route.slot),
            destination,
            destination_movement: TileMovement::new(destination),
            actual_terrain: false,
            operation_placement: false,
            actual_wonder: None,
            source,
            bridge: OnceCell::new(),
            visible: OnceCell::new(),
            wonder: OnceCell::new(),
            cliff: OnceCell::new(),
            facility: OnceCell::new(),
        }
    }

    pub(crate) fn from_tiles(
        rules: &'r Ruleset,
        facts: Facts<'a>,
        (from, source): (PlotId, Option<RouteTileFacts<'a>>),
        route: RouteEdge,
        destination: RouteTileFacts<'a>,
        (actual_terrain, operation_placement): (bool, bool),
    ) -> Self {
        Self {
            rules,
            facts,
            physical: PhysicalCrossing::new(from, route.to, route.slot),
            destination: destination.tile,
            destination_movement: destination.movement,
            actual_terrain,
            operation_placement,
            actual_wonder: destination.actual_wonder,
            source: source.map(|tile| (tile.tile, tile.movement)),
            bridge: OnceCell::new(),
            visible: OnceCell::from(destination.visible),
            wonder: OnceCell::from(destination.wonder),
            cliff: OnceCell::new(),
            facility: OnceCell::new(),
        }
    }

    fn source_tile(&self) -> Option<(&'a Plot, TileMovement)> {
        self.source
    }

    fn source(&self) -> Option<&'a Plot> {
        self.source_tile().map(|(tile, _)| tile)
    }

    fn can_change_shore(&self) -> bool {
        surfaces_can_differ(
            self.source_tile().map(|(_, movement)| movement),
            Some(self.destination_movement),
        )
    }

    fn bridge(&self) -> crate::bridges::Step {
        if !self.operation_placement
            && !self.destination_movement.bridge_site()
            && !self
                .source_tile()
                .is_some_and(|(_, movement)| movement.bridge_site())
        {
            return crate::bridges::Step::default();
        }
        *self.bridge.get_or_init(|| {
            if self.operation_placement {
                return self.physical.bridge(self.rules, self.facts.game);
            }
            self.facts.bridge_step_with_tiles(
                self.rules,
                (self.physical.from, self.source()),
                (self.physical.to, Some(self.destination)),
            )
        })
    }

    fn visible(&self) -> bool {
        *self
            .visible
            .get_or_init(|| self.facts.visible(self.physical.to))
    }

    fn wonder(&self) -> Option<NaturalWonder> {
        *self
            .wonder
            .get_or_init(|| self.facts.wonder(self.physical.to))
    }

    fn cliff_blocked(&self, unit: &Unit, checks_shore: impl FnOnce() -> bool) -> bool {
        (!self.operation_placement && self.can_change_shore() || self.operation_placement)
            && *self.cliff.get_or_init(|| {
                if self.operation_placement {
                    self.facts.game.board.movement_cliff(
                        self.physical.from,
                        self.physical.to,
                        self.physical.slot,
                    )
                } else {
                    self.facts.known_cliff(self.physical.from, self.physical.to)
                }
            })
            && checks_shore()
            && crate::cliffs::shore_blocked(
                self.facts.game,
                unit.owner,
                (self.physical.from, self.physical.to),
                (self.source(), Some(self.destination)),
                self.bridge(),
                unit.embarked,
            )
    }

    fn terrain(&self, unit: &Unit, profile: &MovementCostProfile) -> Option<StepTerrain<'a>> {
        let (from, source_movement) = self.source_tile()?;
        let tiles = [source_movement, self.destination_movement];
        let bridge = if profile.land_transition {
            if self.actual_terrain && !self.operation_placement {
                if tiles.into_iter().any(TileMovement::bridge_site) {
                    self.physical.bridge(self.rules, self.facts.game)
                } else {
                    crate::bridges::Step::default()
                }
            } else {
                self.bridge()
            }
        } else {
            crate::bridges::Step::default()
        };
        let embark_facility = profile.land_transition && !bridge.stock() && {
            let (from_water, to_water) =
                bridge.cliff_surfaces(unit.embarked, tiles[0].water(), tiles[1].water());
            from_water != to_water
                && *self.facility.get_or_init(|| {
                    if self.actual_terrain {
                        embark_facility(self.facts.game, from)
                            || embark_facility(self.facts.game, self.destination)
                    } else {
                        self.facts.embark_facility(self.physical.from)
                            || self.facts.embark_facility(self.physical.to)
                    }
                })
        };
        Some(StepTerrain {
            from,
            to: self.destination,
            tiles,
            river_crossing: self.physical.river(self.facts.game),
            natural_wonder: if self.actual_terrain {
                self.actual_wonder
            } else {
                self.wonder()
            },
            embark_facility,
            bridge,
        })
    }
}

/// Member capabilities that stay fixed while the unit is projected onto route plots.
pub(crate) struct RouteMemberFacts<'r> {
    id: UnitId,
    definition: Option<&'r UnitDef>,
    profile: OnceCell<Option<StepCostProfile>>,
    capabilities: OnceCell<Option<super::MovementCapabilities>>,
    cliff_checks: OnceCell<bool>,
    pricing: OnceCell<StepPricing>,
    full_movement: OnceCell<Option<MovementPoints>>,
    can_attack: bool,
}

impl<'r> RouteMemberFacts<'r> {
    pub(crate) fn new(rules: &'r Ruleset, id: UnitId, unit: &Unit) -> Option<Self> {
        let definition = crate::unit_orders::route_definition(rules, unit)?;
        Some(Self::prepare(id, unit, Some(definition)))
    }

    fn prepare(id: UnitId, unit: &Unit, definition: Option<&'r UnitDef>) -> Self {
        Self {
            id,
            definition,
            profile: OnceCell::new(),
            capabilities: OnceCell::new(),
            cliff_checks: OnceCell::new(),
            pricing: OnceCell::new(),
            full_movement: OnceCell::new(),
            can_attack: can_attack_with_definition(unit, definition),
        }
    }

    pub(crate) fn can_attack(&self) -> bool {
        self.can_attack
    }

    pub(crate) fn domain(&self) -> Domain {
        self.definition.unwrap().domain
    }

    fn capabilities(
        &self,
        rules: &Ruleset,
        facts: Facts<'_>,
    ) -> Option<super::MovementCapabilities> {
        *self
            .capabilities
            .get_or_init(|| facts.capabilities(rules, self.id))
    }

    fn cliff_checks(&self, rules: &Ruleset, unit: &Unit) -> bool {
        *self
            .cliff_checks
            .get_or_init(|| crate::cliffs::land_shore_checks(rules, unit))
    }

    pub(crate) fn landing<'a>(
        &self,
        edge: &RouteEdgeFacts<'a, '_>,
        unit: &Unit,
        (publication, mode): (
            impl FnOnce() -> Option<&'a PlayerEntityKnowledge>,
            RouteLanding,
        ),
        arrival: &OnceCell<Option<bool>>,
        occupants: impl FnOnce(&mut OccupantTest<'a, '_>) -> bool,
    ) -> Landing {
        let (rules, facts) = (edge.rules, edge.facts);
        if edge.cliff_blocked(unit, || self.cliff_checks(rules, unit)) {
            return Landing::Blocked;
        }
        let Some(definition) = self.definition else {
            return Landing::Blocked;
        };
        fact_member_landing(
            edge,
            (self.id, unit, definition),
            (publication, mode),
            || self.capabilities(rules, facts),
            || self.arrives_embarked(edge, unit, arrival).unwrap_or(false),
            occupants,
        )
    }

    fn arrives_embarked(
        &self,
        edge: &RouteEdgeFacts<'_, '_>,
        unit: &Unit,
        arrival: &OnceCell<Option<bool>>,
    ) -> Option<bool> {
        *arrival.get_or_init(|| {
            // Affordability can receive a roster without route landing admission.
            let definition = self
                .definition
                .or_else(|| edge.rules.units.get(unit.kind))?;
            Some(
                definition.domain == Domain::Land
                    && edge.destination_movement.water()
                    && edge.bridge().land_arrives_embarked(unit.embarked, true),
            )
        })
    }

    fn profile(&self, rules: &Ruleset, facts: Facts<'_>) -> Option<&StepCostProfile> {
        self.profile
            .get_or_init(|| StepCostProfile::read(rules, facts.game, self.id))
            .as_ref()
    }

    fn price(
        &self,
        edge: &RouteEdgeFacts<'_, '_>,
        unit: &Unit,
        route: RouteEdge,
    ) -> Option<StepCost> {
        self.price_with_hills(edge, unit, route, false)
    }

    pub(crate) fn price_with_hills(
        &self,
        edge: &RouteEdgeFacts<'_, '_>,
        unit: &Unit,
        route: RouteEdge,
        ignore_hills: bool,
    ) -> Option<StepCost> {
        let (rules, facts) = (edge.rules, edge.facts);
        if !route.adjacent() && !route.tunnel {
            return None;
        }
        let profile = self.profile(rules, facts)?;
        let discounted;
        let profile = if ignore_hills && !profile.base.ignores_hills {
            discounted = StepCostProfile {
                base: MovementCostProfile {
                    ignores_hills: true,
                    ..profile.base
                },
                terrain_discounts: profile.terrain_discounts.clone(),
            };
            &discounted
        } else {
            profile
        };
        price_step(
            unit,
            profile,
            route.adjacent(),
            || route.tunnel,
            || {
                self.definition?;
                edge.terrain(unit, &profile.base)
            },
            || {
                *self
                    .pricing
                    .get_or_init(|| StepPricing::for_unit(rules, facts.game, self.id))
            },
        )
    }

    pub(crate) fn step(
        &self,
        edge_facts: &RouteEdgeFacts<'_, '_>,
        unit: &Unit,
        route: RouteEdge,
        arrival: &OnceCell<Option<bool>>,
    ) -> Option<(StepCost, bool)> {
        Some((
            self.price(edge_facts, unit, route)?,
            self.arrives_embarked(edge_facts, unit, arrival)?,
        ))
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
        let enough =
            if let Some(group) = tactics::active_escort(rules, facts.game, members.first()?.0) {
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

/// The controller and formation domain stay fixed except for projected embarkation.
pub(crate) struct RouteControl {
    index: usize,
    dry_domain: Domain,
}

impl RouteControl {
    pub(crate) fn new(rules: &Ruleset, game: &Game, members: &[(UnitId, Unit)]) -> Option<Self> {
        let id = members.first()?.0;
        if formation_ignores_zone_of_control(rules, game, id) {
            return None;
        }
        let controller = control_member(game, id);
        let index = members.iter().position(|(id, _)| *id == controller)?;
        let dry_domain =
            stock_control_domain(rules, members.iter().map(|(_, unit)| (unit, false)))?;
        Some(Self { index, dry_domain })
    }

    fn domain(&self, embarked: u8) -> Domain {
        if embarked == 0 {
            self.dry_domain
        } else {
            Domain::Sea
        }
    }

    pub(crate) fn disclosed(
        &self,
        rules: &Ruleset,
        facts: Facts<'_>,
        published: bool,
        members: &[(UnitId, Unit)],
        target: (PlotId, Option<PlotId>),
        embarked: u8,
    ) -> bool {
        let (id, mover) = &members[self.index];
        stock_fact_zone_of_control(
            rules,
            facts,
            published,
            (*id, mover),
            target,
            self.domain(embarked),
        )
    }

    /// Operation reachability uses live defensive districts and visible combat projectors.
    pub(crate) fn operation(
        &self,
        rules: &Ruleset,
        game: &Game,
        members: &[(UnitId, Unit)],
        plot: PlotId,
        embarked: u8,
    ) -> bool {
        let (id, mover) = &members[self.index];
        stock_truth_zone_of_control(
            rules,
            game,
            (*id, mover),
            (plot, None),
            self.domain(embarked),
            |source| crate::visibility::unit_visible(rules, game, mover.owner, source),
        )
    }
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
    let Some(definition) = crate::unit_orders::route_definition(rules, unit) else {
        return Affordability::Unaffordable;
    };
    let Some(geometry) = facts.geometry() else {
        return Affordability::Unresolved;
    };
    let escort = facts.escort(id);
    let Ok(query) = StepQuery::new(
        rules,
        facts,
        geometry,
        PreparedStepMember::new(id, unit, Some(definition)),
        escort.ok().flatten(),
        published,
    ) else {
        return Affordability::Unaffordable;
    };
    let assessed = query
        .affordability(RouteEdge {
            to,
            slot: geometry.movement_edge_slot(unit.plot, to),
            tunnel: query.tunnel_exits(None).contains(&to),
        })
        .affordability();
    if escort.is_err() {
        assessed.and(Affordability::Unresolved)
    } else {
        assessed
    }
}

struct PreparedStepMember<'a, 'r> {
    unit: &'a Unit,
    facts: RouteMemberFacts<'r>,
}

impl<'a, 'r> PreparedStepMember<'a, 'r> {
    fn new(id: UnitId, unit: &'a Unit, definition: Option<&'r UnitDef>) -> Self {
        Self {
            unit,
            facts: RouteMemberFacts::prepare(id, unit, definition),
        }
    }
}

struct StepQuery<'a, 'r> {
    rules: &'r Ruleset,
    facts: Facts<'a>,
    geometry: HexGeometry,
    id: UnitId,
    unit: &'a Unit,
    first: PreparedStepMember<'a, 'r>,
    companions: Vec<PreparedStepMember<'a, 'r>>,
    group: Option<tactics::EscortGroup<'a>>,
    published: bool,
    publication: OnceCell<Option<&'a PlayerEntityKnowledge>>,
    residents: OnceCell<&'a crate::model::UnitPlotRoster>,
    ready: OnceCell<bool>,
    source: OnceCell<Option<(&'a Plot, TileMovement)>>,
    source_visible: OnceCell<bool>,
    source_movement_bonus: OnceCell<i32>,
    group_has_moved: OnceCell<bool>,
    movement_marked: OnceCell<bool>,
}

impl<'a, 'r> StepQuery<'a, 'r> {
    fn new(
        rules: &'r Ruleset,
        facts: Facts<'a>,
        geometry: HexGeometry,
        selected: PreparedStepMember<'a, 'r>,
        group: Option<tactics::EscortGroup<'a>>,
        published: bool,
    ) -> Result<Self, &'static str> {
        let (id, unit) = (selected.facts.id, selected.unit);
        let (first, companions) = if let Some(group) = group {
            let read = |member| {
                let peer = facts
                    .owned_unit(member)
                    .filter(|peer| peer.plot == unit.plot)?;
                let definition = crate::unit_orders::route_definition(rules, peer);
                Some(PreparedStepMember::new(member, peer, definition))
            };
            // Keep the selected member's facts when it is the anchor or a companion.
            let mut selected = Some(selected);
            let mut prepared = group.members().map(|member| {
                if member == id {
                    selected.take()
                } else {
                    read(member)
                }
                .ok_or("movement requires all escort members on the same tile")
            });
            (
                prepared.next().unwrap()?,
                prepared.collect::<Result<_, _>>()?,
            )
        } else {
            (selected, Vec::new())
        };
        Ok(Self {
            rules,
            facts,
            geometry,
            id,
            unit,
            first,
            companions,
            group,
            published,
            publication: OnceCell::new(),
            residents: OnceCell::new(),
            ready: OnceCell::new(),
            source: OnceCell::new(),
            source_visible: OnceCell::new(),
            source_movement_bonus: OnceCell::new(),
            group_has_moved: OnceCell::new(),
            movement_marked: OnceCell::new(),
        })
    }

    fn members(&self) -> impl Iterator<Item = &PreparedStepMember<'a, 'r>> {
        std::iter::once(&self.first).chain(&self.companions)
    }

    fn current_member(&self) -> &PreparedStepMember<'a, 'r> {
        if self.first.facts.id == self.id {
            &self.first
        } else {
            self.companions
                .iter()
                .find(|member| member.facts.id == self.id)
                .unwrap()
        }
    }

    fn opening_movement(&self) -> bool {
        !ordinary_move_stopped(self.rules, self.facts.game, self.id)
            && !super::remaining_movement(self.rules, self.facts.game, self.id).is_empty()
            && (self.group.is_some() || !self.unit.movement.is_empty())
    }

    fn can_step(&self) -> bool {
        *self.ready.get_or_init(|| {
            self.opening_movement()
                && (self.group.is_none()
                    || tactics::compatible_escort_members(
                        self.rules,
                        self.first.unit,
                        self.first.unit.embarked,
                        self.companions
                            .iter()
                            .map(|member| (member.unit, member.unit.embarked)),
                    ))
        })
    }

    fn source_tile(&self) -> Option<(&'a Plot, TileMovement)> {
        *self.source.get_or_init(|| {
            let tile = self.facts.tile(self.unit.plot)?;
            Some((tile, TileMovement::new(tile)))
        })
    }

    fn source(&self) -> Option<&'a Plot> {
        self.source_tile().map(|(tile, _)| tile)
    }

    fn tunnel_exits(
        &self,
        adjacent: Option<crate::movement::portals::TunnelSources>,
    ) -> Vec<PlotId> {
        // Route definitions and movement capabilities assign land to the same units.
        if self
            .current_member()
            .facts
            .definition
            .is_none_or(|definition| definition.domain != Domain::Land)
        {
            return Vec::new();
        }
        let tile = |plot| {
            if plot == self.unit.plot {
                self.source()
            } else {
                self.facts.tile(plot)
            }
        };
        let (rules, facts, from) = (self.rules, self.facts, self.unit.plot);
        if let Some(sources) = adjacent {
            crate::movement::portals::known_exits_with_sources(
                rules,
                facts.game,
                facts.actor,
                from,
                tile,
                |_| sources,
            )
        } else {
            crate::movement::portals::known_exits(rules, facts.game, facts.actor, from, tile)
        }
    }

    fn cliff_blocked(
        &self,
        to: PlotId,
        destination: Option<&Plot>,
        bridge: impl Fn() -> crate::bridges::Step,
    ) -> bool {
        if !self.facts.known_cliff(self.unit.plot, to) {
            return false;
        }
        self.members().any(|member| {
            member.facts.cliff_checks(self.rules, member.unit)
                && crate::cliffs::shore_blocked(
                    self.facts.game,
                    member.unit.owner,
                    (self.unit.plot, to),
                    (self.source(), destination),
                    bridge(),
                    member.unit.embarked,
                )
        })
    }

    fn unknown_cliff_blocked(&self, to: PlotId) -> bool {
        if !surfaces_can_differ(self.source_tile().map(|(_, movement)| movement), None) {
            return false;
        }
        let bridge = OnceCell::new();
        self.cliff_blocked(to, None, || {
            *bridge.get_or_init(|| {
                self.facts.bridge_step_with_tiles(
                    self.rules,
                    (self.unit.plot, self.source()),
                    (to, None),
                )
            })
        })
    }

    fn publication(&self) -> Option<&'a PlayerEntityKnowledge> {
        if !self.published {
            return None;
        }
        *self
            .publication
            .get_or_init(|| self.facts.published_units(true))
    }

    fn assess<const QUOTE: bool>(
        &self,
        route: RouteEdge,
        destination: Option<&'a Plot>,
    ) -> StepAssessment {
        if !route.adjacent() && !route.tunnel {
            return StepAssessment::Blocked;
        }
        let Some(destination) = destination else {
            return if self.unknown_cliff_blocked(route.to)
                || self.members().any(|member| {
                    member.facts.definition.is_none_or(|definition| {
                        !route.adjacent() && definition.domain != Domain::Land
                    })
                }) {
                StepAssessment::Blocked
            } else {
                StepAssessment::Conditional
            };
        };
        let edge = self.edge(route, destination);
        let occupants = OnceCell::new();
        let arrivals = [const { OnceCell::new() }; 3];
        if self.members().zip(&arrivals).any(|(member, arrival)| {
            !route.adjacent()
                && member
                    .facts
                    .definition
                    .is_none_or(|def| def.domain != Domain::Land)
                || !member
                    .facts
                    .landing(
                        &edge,
                        member.unit,
                        (|| self.publication(), RouteLanding::Move),
                        arrival,
                        |test| self.any_visible_occupant(edge.physical.to, &occupants, test),
                    )
                    .can_stop()
        }) {
            return StepAssessment::Blocked;
        }
        self.step_affordability::<QUOTE>(route, &edge, &arrivals)
    }

    // Move landing visits occupants only after confirming destination visibility.
    fn any_visible_occupant(
        &self,
        to: PlotId,
        formation_occupants: &OnceCell<Vec<Occupant<'a>>>,
        test: &mut OccupantTest<'a, '_>,
    ) -> bool {
        let visit = |predicate: &mut OccupantTest<'a, '_>| {
            let residents = self
                .residents
                .get_or_init(|| self.facts.game.units.units_by_plot());
            self.facts.units_at_with_disclosure(
                self.rules,
                (to, residents.get(to).unwrap_or_default()),
                || true,
                || self.publication(),
                predicate,
            )
        };
        if self.group.is_none() {
            return visit(test);
        }
        formation_occupants
            .get_or_init(|| {
                let mut occupants = Vec::new();
                visit(&mut |occupant| {
                    occupants.push(occupant);
                    false
                });
                occupants
            })
            .iter()
            .copied()
            .any(test)
    }

    #[inline]
    fn edge(&self, route: RouteEdge, destination: &'a Plot) -> RouteEdgeFacts<'a, 'r> {
        RouteEdgeFacts::new(
            self.rules,
            self.facts,
            (self.unit.plot, self.source_tile()),
            route,
            destination,
        )
    }

    fn affordability(&self, route: RouteEdge) -> StepAssessment {
        if !self.opening_movement() {
            return StepAssessment::Blocked;
        }
        let Some(destination) = self.facts.tile(route.to) else {
            return if self.unknown_cliff_blocked(route.to) {
                StepAssessment::Blocked
            } else {
                StepAssessment::Conditional
            };
        };
        let edge = self.edge(route, destination);
        if self.members().any(|member| {
            edge.cliff_blocked(member.unit, || {
                member.facts.cliff_checks(self.rules, member.unit)
            })
        }) {
            StepAssessment::Blocked
        } else {
            self.step_affordability::<false>(route, &edge, &[const { OnceCell::new() }; 3])
        }
    }

    fn step_affordability<const QUOTE: bool>(
        &self,
        route: RouteEdge,
        edge: &RouteEdgeFacts<'a, 'r>,
        arrivals: &[OnceCell<Option<bool>>; 3],
    ) -> StepAssessment {
        let (rules, facts) = (self.rules, self.facts);
        let to = route.to;
        let arrives = |member: &PreparedStepMember<'_, '_>, index: usize| {
            member
                .facts
                .arrives_embarked(edge, member.unit, &arrivals[index])
        };
        if self.group.is_some() {
            let Some(anchor) = arrives(&self.first, 0) else {
                return StepAssessment::Blocked;
            };
            if self
                .companions
                .iter()
                .enumerate()
                .any(|(index, member)| arrives(member, index + 1).is_none())
                || !tactics::compatible_escort_members(
                    rules,
                    self.first.unit,
                    anchor,
                    self.companions
                        .iter()
                        .enumerate()
                        .map(|(index, member)| (member.unit, arrives(member, index + 1).unwrap())),
                )
            {
                return StepAssessment::Blocked;
            }
        }
        if !edge.visible()
            || !*self
                .source_visible
                .get_or_init(|| facts.visible(self.unit.plot))
        {
            // Remembered terrain can block entry. Only current terrain can quote a budget.
            return StepAssessment::Conditional;
        }
        let Some(source) = edge.source() else {
            return StepAssessment::Conditional;
        };
        let delta = if facts.game.systems.congress.competitions.is_empty() {
            0
        } else {
            let source_bonus = self
                .source_movement_bonus
                .get_or_init(|| facts.movement_bonus(self.unit.owner, source));
            facts.movement_bonus(self.unit.owner, edge.destination) - source_bonus
        };
        let budget = if let Some(group) = self.group {
            let member = |id| self.members().find(|member| member.facts.id == id).unwrap();
            formation_movement(rules, facts.game, group, delta, |id| member(id).unit)
        } else {
            self.unit.movement.with_whole_bonus(delta)
        };
        if budget.is_empty() {
            return StepAssessment::Blocked;
        }
        let has_moved = || {
            if let Some(group) = self.group {
                return *self
                    .group_has_moved
                    .get_or_init(|| group.has_moved(rules, facts.game));
            }
            *self
                .movement_marked
                .get_or_init(|| tactics::escort_movement_marked(facts.game, self.id))
                || self
                    .first
                    .facts
                    .full_movement
                    .get_or_init(|| {
                        self.unit
                            .movement_start
                            .or_else(|| facts.full_movement(rules, self.id))
                    })
                    .is_some_and(|full| budget < full.with_whole_bonus(delta))
        };
        // A fresh unit with movement may spend its full budget on any ordinary edge.
        // Tunnels still need an exact price because they require two full points.
        if !QUOTE
            && route.adjacent()
            && !route.tunnel
            && self
                .members()
                .all(|member| member.facts.definition.is_some())
            && !has_moved()
        {
            return StepAssessment::Affordable;
        }
        let cost = |member: &PreparedStepMember<'_, '_>| {
            let tunnel = route.tunnel
                && member
                    .facts
                    .capabilities(rules, facts)
                    .is_some_and(|caps| caps.domain == Domain::Land);
            member
                .facts
                .price(edge, member.unit, RouteEdge { tunnel, ..route })
        };
        let mut combined = cost(&self.first)
            .and_then(|first| {
                self.companions.iter().try_fold(first, |combined, member| {
                    Some(combined.combine(cost(member)?))
                })
            })
            .and_then(StepCost::with_tunnel);
        if QUOTE
            && !formation_ignores_zone_of_control(rules, facts.game, self.id)
            && let Some(cost) = combined.as_mut()
            && let Some(mover) = facts.owned_unit(control_member(facts.game, self.id))
            && let Some(domain) = current_control_domain(rules, facts.game, self.id)
        {
            cost.stop = stock_fact_zone_of_control(
                rules,
                facts,
                self.published,
                (self.id, mover),
                (to, Some(to)),
                domain,
            );
        }

        if QUOTE {
            combined = combined.map(|cost| {
                cost.stock_settlement(budget, self.members().any(|member| member.facts.can_attack))
            });
        }
        let has_moved =
            combined.is_some_and(|cost| !cost.strict && cost.price > budget) && has_moved();
        match formation_affordability(combined, budget, has_moved) {
            Affordability::Unaffordable => StepAssessment::Blocked,
            Affordability::Unresolved => StepAssessment::Conditional,
            Affordability::Affordable if !QUOTE => StepAssessment::Affordable,
            Affordability::Affordable => {
                let cost = combined.unwrap();
                let remaining = if let Some(group) = self.group {
                    group.movement_allowance(rules, facts.game, |id| {
                        let (index, member) = self
                            .members()
                            .enumerate()
                            .find(|(_, member)| member.facts.id == id)
                            .unwrap();
                        let unit = member.unit;
                        let embarked = arrives(member, index).unwrap_or(unit.embarked);
                        let cap = fact_transition_cap(rules, facts, id, unit, to, embarked);
                        let budget = unit.movement.with_whole_bonus(delta);
                        super::effective_personal_movement(
                            rules,
                            facts.game,
                            id,
                            unit,
                            cost.remaining_after_cap(budget, cap),
                        )
                    })
                } else {
                    let cap = arrives(&self.first, 0).and_then(|embarked| {
                        fact_transition_cap(rules, facts, self.id, self.unit, to, embarked)
                    });
                    cost.remaining_after_cap(budget, cap)
                };
                StepAssessment::Known { remaining }
            }
        }
    }

    fn move_to_suggestions(&self) -> Vec<PlotId> {
        let Some(caps) = self
            .current_member()
            .facts
            .capabilities(self.rules, self.facts)
        else {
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
    Affordable,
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
            Self::Affordable | Self::Known { .. } => Affordability::Affordable,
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
