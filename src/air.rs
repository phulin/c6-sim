//! Approximate, public-documentation-inspired air operations. Decisions are external.
use crate::model::DistrictKind;
mod airlift;
pub(crate) use airlift::{
    Plan as AirliftPlan, apply_prepared as apply_airlift, prepare as prepare_airlift,
};
mod combat;
mod contamination;
pub(crate) use contamination::{
    Plan as CleanFalloutPlan, apply as apply_clean_fallout, prepare as prepare_clean_fallout,
};
mod decision;
mod orders;
pub use orders::DecisionScope;
pub(crate) use orders::Orders;
mod pillage;
pub use pillage::BombingTarget;
pub(crate) use pillage::{
    Plan as AirPillagePlan, apply_prepared as apply_pillage, prepare as prepare_pillage,
};
mod rebase;
mod wmd;
use crate::lifecycle::remove_unit;
use crate::research_boosts::{self, Event as ResearchEvent, Historical};
use crate::{
    culture::{CombatResultDamage, record_stock_combat},
    fortifications::{self, FortifiedSiteId},
    ids::*,
    model::*,
    rules::{Domain, Ruleset, UnitClass, UnitDef},
    tactics::{CombatDamageRoll, roll_damage_base},
};
use combat::intercept;
pub use combat::{direct_target_allowed, ranged_target_allowed};
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
pub use wmd::{Device, Launcher, on_project_completed, validate_project};
pub(crate) use wmd::{
    LaunchPlan, apply_launch, apply_project_completion, prepare_launch,
    validate_project_requirements,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Base {
    City(CityId),
    Aerodrome(DistrictId),
    Airstrip(PlotId),
    Carrier(UnitId),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Aircraft {
    pub base: Base,
    /// The deployment coordinate, retained as an activity marker if stock
    /// field upgrade placement fails and the successor remains off the map.
    pub patrol: Option<PlotId>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Arsenal {
    pub manhattan: bool,
    pub ivy: bool,
    pub nuclear: u32,
    pub thermonuclear: u32,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub aircraft: BTreeMap<UnitId, Aircraft>,
    /// Stock children in attachment order, shared across bases. Older saves
    /// without this history use UnitId order for their existing pairings.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachment_order: Vec<UnitId>,
    /// Destinations that accepted a pairing but refused a placed aircraft.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    failed_rebase_landings: BTreeMap<UnitId, PlotId>,
    /// Ownership of stock Airstrips built separately from the plot's territory.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub airstrip_owners: BTreeMap<PlotId, PlayerId>,
    pub arsenals: BTreeMap<PlayerId, Arsenal>,
    pub fallout: BTreeMap<PlotId, u32>,
    pub detonations: u32,
}

impl State {
    pub(crate) fn pair_aircraft(&mut self, rules: &Ruleset, id: UnitId, aircraft: Aircraft) {
        self.clear_failed_rebase_landing(id);
        let base = aircraft.base;
        let previous = self.aircraft.insert(id, aircraft);
        if rebase::stock(rules) && previous.as_ref().is_none_or(|old| old.base != base) {
            if previous.is_some() {
                self.attachment_order.retain(|&child| child != id);
            }
            self.attachment_order.push(id);
        }
    }

    pub(crate) fn unpair_aircraft(&mut self, id: UnitId) -> Option<Aircraft> {
        let aircraft = self.aircraft.remove(&id)?;
        self.clear_failed_rebase_landing(id);
        self.attachment_order.retain(|&child| child != id);
        Some(aircraft)
    }

    pub(crate) fn failed_rebase_landing(&self, id: UnitId) -> Option<PlotId> {
        self.failed_rebase_landings.get(&id).copied()
    }

    pub(crate) fn record_failed_rebase_landing(&mut self, id: UnitId, plot: PlotId) {
        self.failed_rebase_landings.insert(id, plot);
    }

    pub(crate) fn clear_failed_rebase_landing(&mut self, id: UnitId) {
        self.failed_rebase_landings.remove(&id);
    }

    fn aircraft_in_attachment_order(&self) -> impl Iterator<Item = (UnitId, &Aircraft)> {
        let attached: BTreeSet<_> = self.attachment_order.iter().copied().collect();
        self.aircraft
            .iter()
            .filter_map(move |(&id, aircraft)| (!attached.contains(&id)).then_some((id, aircraft)))
            .chain(
                self.attachment_order
                    .iter()
                    .filter_map(|&id| self.aircraft.get(&id).map(|aircraft| (id, aircraft))),
            )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Unit(UnitId),
    City(CityId),
    District(DistrictId),
    /// The coordinate selected by a stock Air Attack order.
    Plot(PlotId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StrikeTarget {
    Unit(UnitId),
    City(CityId),
    District(DistrictId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StrikePrimary {
    Entity(StrikeTarget),
    GreatPerson(u32),
    Location,
}

impl StrikeTarget {
    fn from_alias(target: Target) -> Option<Self> {
        Some(match target {
            Target::Unit(id) => Self::Unit(id),
            Target::City(id) => Self::City(id),
            Target::District(id) => Self::District(id),
            Target::Plot(_) => return None,
        })
    }
}

impl From<StrikeTarget> for crate::engine::AttackTarget {
    fn from(target: StrikeTarget) -> Self {
        match target {
            StrikeTarget::Unit(id) => Self::Unit(id),
            StrikeTarget::City(id) => Self::City(id),
            StrikeTarget::District(id) => Self::District(id),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Airlift {
        unit: UnitId,
        airport: DistrictId,
        plot: PlotId,
    },
    Rebase {
        unit: UnitId,
        base: Base,
    },
    Patrol {
        unit: UnitId,
        plot: PlotId,
    },
    ReturnToBase {
        unit: UnitId,
    },
    Pillage {
        unit: UnitId,
        target: BombingTarget,
    },
    Strike {
        unit: UnitId,
        target: Target,
    },
    Launch {
        launcher: Launcher,
        device: Device,
        plot: PlotId,
    },
    CleanFallout {
        unit: UnitId,
    },
}
pub fn base_info(
    rules: &Ruleset,
    game: &Game,
    base: Base,
) -> Option<(Option<PlayerId>, PlotId, usize)> {
    base_details(rules, game, base, false)
}

fn base_details(
    rules: &Ruleset,
    game: &Game,
    base: Base,
    allow_pillaged: bool,
) -> Option<(Option<PlayerId>, PlotId, usize)> {
    match base {
        Base::City(id) => game.cities.get(id).map(|c| (Some(c.owner), c.plot, 1)),
        Base::Aerodrome(id) => game
            .districts
            .get(id)
            .filter(|d| {
                d.kind == DistrictKind::Aerodrome
                    && crate::production::district_completed(d)
                    && (allow_pillaged || !d.pillaged)
            })
            .and_then(|d| {
                game.cities
                    .get(d.city)
                    .map(|c| (Some(c.owner), d.plot, district_air_slots(game, id, d)))
            }),
        Base::Airstrip(id) => game
            .board
            .get(id)
            .filter(|p| {
                if allow_pillaged {
                    is_airstrip(p)
                } else {
                    intact_airstrip(p)
                }
            })
            .map(|p| (airstrip_owner(rules, game, id, p), id, 3)),
        Base::Carrier(id) => game
            .units
            .get(id)
            .filter(|u| {
                rules
                    .units
                    .get_kind(&u.kind)
                    .is_some_and(|d| d.class == UnitClass::NavalCarrier)
            })
            .map(|u| {
                (
                    Some(u.owner),
                    u.plot,
                    2 + ["flight_deck", "hangar_deck", "folding_wings"]
                        .iter()
                        .filter(|k| u.promotions.contains(k))
                        .count(),
                )
            }),
    }
}

pub(crate) fn district_air_slots(game: &Game, id: DistrictId, district: &District) -> usize {
    let base = match district.kind {
        DistrictKind::CityCenter => 1,
        DistrictKind::Aerodrome => {
            2 + usize::from(district.building_operational("hangar"))
                + usize::from(district.building_operational("airport"))
        }
        _ => 0,
    };
    base + crate::culture::district_bonus(game, id, crate::culture::DistrictBonusKind::AirSlots)
        .max(0) as usize
}

pub(crate) fn airstrip_owner(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    tile: &Plot,
) -> Option<PlayerId> {
    if rules.id == crate::content::STOCK_RULESET_ID {
        game.improvement_owner_at(plot, tile)
    } else {
        tile.owner
    }
}

pub(crate) fn stock_airstrip_occupation_plot<'a>(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    tile_at: impl FnOnce(PlotId) -> Option<&'a Plot>,
) -> Option<PlotId> {
    // The stock Airstrip checks pass the improvement definition's zero-based
    // index to the owned-improvement query as a plot index.
    let plot = PlotId(13);
    let tile = tile_at(plot)?;
    let owner = if is_airstrip(tile) {
        airstrip_owner(rules, game, plot, tile)
    } else {
        tile.improvement.as_ref()?;
        tile.owner
    };
    (owner == Some(actor)).then_some(plot)
}

/// Neutral airstrips are shared infrastructure under authored rules.
/// Capacity belongs to the base, not to each civilization. Territorial bases
/// retain owner-only access and hostile surface units can close fixed airfields.
pub fn base_access(rules: &Ruleset, game: &Game, actor: PlayerId, base: Base) -> bool {
    accessible_base_plot(rules, game, actor, base).is_some()
}

fn accessible_base_plot(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    base: Base,
) -> Option<PlotId> {
    let (owner, plot, _) = base_info(rules, game, base)?;
    has_base_access(rules, game, actor, base, owner, plot).then_some(plot)
}

pub(crate) fn deployed(game: &Game, id: UnitId) -> bool {
    game.systems
        .air
        .aircraft
        .get(&id)
        .is_some_and(|aircraft| aircraft.patrol.is_some())
}

pub(crate) fn stock_carrier_children(rules: &Ruleset, game: &Game, carrier: UnitId) -> Vec<UnitId> {
    let Some((Some(owner), _, _)) = base_details(rules, game, Base::Carrier(carrier), true) else {
        return Vec::new();
    };
    game.systems
        .air
        .aircraft_in_attachment_order()
        .filter_map(|(id, aircraft)| {
            (aircraft.base == Base::Carrier(carrier)
                && game.units.registered_owner(id) == Some(owner))
            .then_some(id)
        })
        .collect()
}

/// Stock Airstrip pairing uses the aircraft owner's installation at this plot.
/// The aircraft's serialized owner and Base together retain that identity if the
/// installation is replaced, including in saves written before this check.
fn matches_installed_base(game: &Game, id: UnitId, base: Base) -> bool {
    if game.ruleset_id == crate::content::STOCK_RULESET_ID
        && let Base::Airstrip(plot) = base
    {
        return game
            .board
            .get(plot)
            .filter(|tile| is_airstrip(tile))
            .zip(game.units.registered_owner(id))
            .is_some_and(|(tile, owner)| {
                game.improvement_owner_at(plot, tile)
                    .is_none_or(|installation_owner| installation_owner == owner)
            });
    }
    true
}

/// Record combat activity while preserving the patrol's readiness and recovery eligibility.
pub(crate) fn mark_patrol_combat(game: &mut Game, id: UnitId) {
    if deployed(game, id) {
        game.units.get_mut(id).unwrap().activity = UnitActivity::Attacked;
    }
}

fn retain_legacy_recovery_after_activity(unit: &mut Unit) {
    // These paths previously allowed further recovery for eligible bombers with Tactical Maintenance.
    let eligible =
        unit.recovery_eligible != Some(false) && unit.promotions.contains("tactical_maintenance");
    unit.recovery_eligible = Some(eligible);
}

fn fixed_airfield(base: Base) -> bool {
    matches!(base, Base::Aerodrome(_) | Base::Airstrip(_))
}

fn owner_access(actor: PlayerId, owner: Option<PlayerId>) -> bool {
    owner.is_none_or(|owner| owner == actor)
}

fn has_base_access(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    base: Base,
    owner: Option<PlayerId>,
    plot: PlotId,
) -> bool {
    owner_access(actor, owner)
        && (!fixed_airfield(base)
            || !game.units.iter().any(|(id, unit)| {
                ((unit.plot == plot
                    && blocks_airfield_access(rules, owner, &unit.kind, unit.embarked))
                    || owner.is_none() && airstrip_home(game, id) == Some(base))
                    && hostile_occupant(game, actor, unit)
            }))
}

fn blocks_airfield_access(
    rules: &Ruleset,
    owner: Option<PlayerId>,
    kind: &UnitKind,
    embarked: bool,
) -> bool {
    (owner.is_none() || !embarked) && blocking_surface_kind(rules, kind)
}

fn hostile_occupant(game: &Game, actor: PlayerId, unit: &Unit) -> bool {
    unit.hp > 0 && crate::systems::is_at_war(game, actor, unit.owner)
}

fn airstrip_home(game: &Game, id: UnitId) -> Option<Base> {
    let base = game.systems.air.aircraft.get(&id)?.base;
    matches!(base, Base::Airstrip(_)).then_some(base)
}

#[derive(Default)]
struct FixedBaseBlockers {
    surface_plots: BTreeSet<PlotId>,
    embarked_plots: BTreeSet<PlotId>,
    airstrip_homes: BTreeSet<Base>,
}

/// A full observation can share one occupant scan across rebase and recruitment.
pub(crate) struct BaseAccessIndex<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    blockers: OnceCell<FixedBaseBlockers>,
}

impl<'a> BaseAccessIndex<'a> {
    pub(crate) fn new(rules: &'a Ruleset, game: &'a Game, actor: PlayerId) -> Self {
        Self {
            rules,
            game,
            actor,
            blockers: OnceCell::new(),
        }
    }

    pub(crate) fn allows(&self, base: Base, owner: Option<PlayerId>, plot: PlotId) -> bool {
        let owner_allowed = owner_access(self.actor, owner);
        if !owner_allowed || !fixed_airfield(base) {
            return owner_allowed;
        }
        let blockers = self.blockers.get_or_init(|| {
            let mut blockers = FixedBaseBlockers::default();
            for (id, unit) in self.game.units.iter() {
                if !hostile_occupant(self.game, self.actor, unit) {
                    continue;
                }
                if blocking_surface_kind(self.rules, &unit.kind) {
                    if unit.embarked {
                        blockers.embarked_plots.insert(unit.plot);
                    } else {
                        blockers.surface_plots.insert(unit.plot);
                    }
                }
                blockers.airstrip_homes.extend(airstrip_home(self.game, id));
            }
            blockers
        });
        !blockers.surface_plots.contains(&plot)
            && (owner.is_some()
                || !blockers.embarked_plots.contains(&plot)
                    && !blockers.airstrip_homes.contains(&base))
    }
}

/// A visible plane at an intact fixed airfield can yield to ground occupation.
pub(crate) fn grounded_at_airfield(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> bool {
    unit.hp > 0
        && game.systems.air.aircraft.get(&id).is_some_and(|aircraft| {
            aircraft.patrol.is_none()
                && fixed_airfield(aircraft.base)
                && matches_installed_base(game, id, aircraft.base)
                && base_details(rules, game, aircraft.base, rebase::stock(rules))
                    .is_some_and(|(_, plot, _)| plot == unit.plot)
        })
}
fn required_unit_definition<'r>(rules: &'r Ruleset, kind: &UnitKind) -> &'r UnitDef {
    rules.units.get_kind(kind).expect("unit definition")
}

pub(crate) fn blocking_surface_unit(rules: &Ruleset, kind: &str) -> bool {
    rules.units.get(kind).is_some_and(blocks_airbase)
}

fn blocking_surface_kind(rules: &Ruleset, kind: &UnitKind) -> bool {
    rules.units.get_kind(kind).is_some_and(blocks_airbase)
}

fn blocks_airbase(definition: &UnitDef) -> bool {
    definition.domain != Domain::Air
        && definition.melee > 0
        && !matches!(
            definition.class,
            UnitClass::Civilian | UnitClass::Support | UnitClass::Religious
        )
}
pub fn bases(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Base> {
    let mut out: Vec<_> = game
        .cities
        .iter()
        .map(|(i, _)| Base::City(i))
        .chain(game.districts.iter().map(|(i, _)| Base::Aerodrome(i)))
        .chain(game.board.ids().map(Base::Airstrip))
        .chain(game.units.iter().map(|(i, _)| Base::Carrier(i)))
        .collect();
    out.retain(|b| base_access(rules, game, actor, *b));
    out
}
pub(crate) fn occupancy(game: &Game, base: Base) -> usize {
    game.systems
        .air
        .aircraft
        .iter()
        .filter(|&(&id, a)| a.base == base && matches_installed_base(game, id, base))
        .count()
}
pub fn can_deploy(rules: &Ruleset, game: &Game, actor: PlayerId, plot: PlotId) -> bool {
    bases(rules, game, actor).into_iter().any(|b| {
        base_info(rules, game, b).is_some_and(|(_, p, n)| p == plot && occupancy(game, b) < n)
    })
}

fn completed_aerodrome(game: &Game, city: CityId) -> Option<DistrictId> {
    game.cities.get(city)?.districts.iter().copied().find(|id| {
        game.districts.get(*id).is_some_and(|d| {
            d.city == city
                && d.kind == DistrictKind::Aerodrome
                && crate::production::district_completed(d)
        })
    })
}

pub(crate) fn check_training(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
) -> Result<(), &'static str> {
    let (base, (owner, plot, capacity)) = completed_aerodrome(game, city)
        .map(Base::Aerodrome)
        .and_then(|base| base_info(rules, game, base).map(|info| (base, info)))
        .ok_or("aircraft training requires an operational Aerodrome in this city")?;
    if fallout_at(game, plot) {
        return Err("the Aerodrome is contaminated by fallout");
    }
    if owner.is_some_and(|actor| !has_base_access(rules, game, actor, base, owner, plot)) {
        return Err("the Aerodrome is occupied by an enemy combat unit");
    }
    if occupancy(game, base) >= capacity {
        return Err("the Aerodrome has no free aircraft slots");
    }
    Ok(())
}

/// Deployment tries the city's Aerodrome and can fall back to its City Center.
pub(crate) fn recruitment_slots(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    occupied: impl Fn(Base) -> usize,
    access_index: Option<&BaseAccessIndex<'_>>,
) -> impl Iterator<Item = (Base, PlotId)> {
    completed_aerodrome(game, city)
        .into_iter()
        .flat_map(move |id| [Base::Aerodrome(id), Base::City(city)])
        .filter_map(move |base| {
            let (owner, plot, capacity) = base_info(rules, game, base)?;
            let actor = owner?;
            (occupied(base) < capacity
                && (!matches!(base, Base::Aerodrome(_)) || !fallout_at(game, plot))
                && access_index.map_or_else(
                    || has_base_access(rules, game, actor, base, owner, plot),
                    |index| index.allows(base, owner, plot),
                ))
            .then_some((base, plot))
        })
}

pub(crate) struct StockTrainingSite {
    pub(crate) base: Base,
    pub(crate) plot: Option<PlotId>,
}

pub(crate) fn stock_training_site(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    kind: &str,
) -> StockTrainingSite {
    let city_state = game.cities.get(city).unwrap();
    let owner = city_state.owner;
    // The factory chooses one site. Training and purchase admission handle capacity.
    let (base, plot) = completed_aerodrome(game, city)
        .map(Base::Aerodrome)
        .and_then(|base| {
            let (_, plot, _) = base_info(rules, game, base)?;
            (!fallout_at(game, plot) && !rebase::stock_occupied(rules, game, owner, plot))
                .then_some((base, plot))
        })
        .unwrap_or((Base::City(city), city_state.plot));
    // The initial placement has no location layer, so a resident does not block it.
    let unit = Unit {
        owner,
        kind: game.units.kind_for_key(kind),
        plot,
        ..Unit::default()
    };
    let placed = crate::diplomacy::border_expulsion::stock_direct_unit_placement(
        rules,
        game,
        &unit,
        &rules.units[kind],
    )
    .map(|(plot, _)| plot);
    StockTrainingSite { base, plot: placed }
}

fn ready_for_air_attack<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    id: UnitId,
) -> Result<&'a Unit, String> {
    if rebase::stock(rules) {
        let unit = game
            .units
            .get(id)
            .filter(|unit| unit.owner == actor && unit.hp > 0 && unit.attacks_remaining > 0)
            .ok_or("aircraft not ready")?;
        if game.board.get(unit.plot).is_none()
            || !rules
                .units
                .get_kind(&unit.kind)
                .is_some_and(|definition| definition.domain == Domain::Air)
        {
            return Err("unit is not an on-map aircraft".into());
        }
        if !crate::tactics::can_attack_after_moving(rules, game, id) {
            return Err("aircraft cannot attack after moving".into());
        }
        return Ok(unit);
    }
    ready_at_base(rules, game, actor, id).map(|(unit, _, _)| unit)
}

fn ready_at_base<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    id: UnitId,
) -> Result<(&'a Unit, Base, PlotId), String> {
    ready_with_access(rules, game, actor, id, |base| {
        accessible_base_plot(rules, game, actor, base)
    })
}

fn ready_with_access<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    id: UnitId,
    resolve_home: impl FnOnce(Base) -> Option<PlotId>,
) -> Result<(&'a Unit, Base, PlotId), String> {
    let (unit, base) = ready_based_aircraft(rules, game, actor, id)?;
    let home = matches_installed_base(game, id, base)
        .then(|| resolve_home(base))
        .flatten()
        .ok_or("unit is not a based aircraft")?;
    Ok((unit, base, home))
}

fn ready_owned_unit(game: &Game, actor: PlayerId, id: UnitId) -> Result<&Unit, String> {
    game.units
        .get(id)
        .filter(|unit| unit.owner == actor && unit.hp > 0 && !unit.movement.is_empty())
        .ok_or_else(|| "aircraft not ready".into())
}

fn ready_based_aircraft<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    id: UnitId,
) -> Result<(&'a Unit, Base), String> {
    let unit = ready_owned_unit(game, actor, id)?;
    let aircraft = game
        .systems
        .air
        .aircraft
        .get(&id)
        .filter(|_| {
            rules
                .units
                .get_kind(&unit.kind)
                .is_some_and(|d| d.domain == Domain::Air)
        })
        .ok_or("unit is not a based aircraft")?;
    Ok((unit, aircraft.base))
}

fn patrol_origin(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    base: Base,
    live_origin: impl FnOnce() -> Option<PlotId>,
) -> Option<PlotId> {
    if matches_installed_base(game, id, base) {
        return live_origin();
    }
    // A former stock Airstrip remains the fighter's deployment origin.
    if rebase::stock(rules)
        && let Base::Airstrip(plot) = base
    {
        return game.board.get(plot).map(|_| plot);
    }
    None
}

fn recall_base(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: UnitId,
) -> Result<Base, &'static str> {
    if rebase::stock(rules) {
        return Err("use Rebase to return aircraft to their base under stock rules");
    }
    let unit = game.units.get(id).ok_or("missing aircraft")?;
    game.systems
        .air
        .aircraft
        .get(&id)
        .filter(|aircraft| unit.owner == actor && unit.hp > 0 && aircraft.patrol.is_some())
        .map(|aircraft| aircraft.base)
        .ok_or("aircraft is not patrolling")
}

fn target_info(game: &Game, t: StrikeTarget) -> Option<(PlayerId, PlotId)> {
    match t {
        StrikeTarget::Unit(id) => game.units.get(id).map(|u| (u.owner, u.plot)),
        StrikeTarget::City(id) => game.cities.get(id).map(|c| (c.owner, c.plot)),
        StrikeTarget::District(id) => game
            .districts
            .get(id)
            .and_then(|d| Some((game.cities.get(d.city)?.owner, d.plot))),
    }
}
fn patrol_territory_allowed(game: &Game, actor: PlayerId, plot: PlotId) -> bool {
    game.board.get(plot).is_some_and(|tile| {
        tile.owner.is_none_or(|owner| {
            owner == actor || crate::diplomacy::alliance(game, actor, owner).is_some()
        })
    })
}

pub(crate) struct FlightPlan {
    unit: UnitId,
    plot: PlotId,
    aircraft: Aircraft,
    settlement: FlightSettlement,
}

enum FlightSettlement {
    Flight,
    Recall,
    StockRebase,
}

pub(crate) fn prepare_flight(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<FlightPlan, String> {
    let player = game
        .players
        .get(actor)
        .filter(|p| p.alive)
        .ok_or("unknown or eliminated player")?;
    match *cmd {
        Command::Rebase { unit, base } if rebase::stock(rules) => {
            let rebase =
                rebase::StockRebase::new(rules, game, actor, unit).ok_or("aircraft not ready")?;
            let (base, plot) = rebase.prepare(base)?;
            Ok(FlightPlan {
                unit,
                plot,
                aircraft: Aircraft { base, patrol: None },
                settlement: FlightSettlement::StockRebase,
            })
        }
        Command::Rebase { unit, base } => {
            let (u, current_base, _) = ready_at_base(rules, game, actor, unit)?;
            if let Base::Airstrip(plot) = base
                && !player.visible.contains(&plot)
                && !player
                    .known_plots
                    .get(&plot)
                    .is_some_and(|tile| known_airstrip_site(tile, actor))
            {
                return Err("airstrip is not known as an available base".into());
            }
            let (owner, plot, capacity) = base_info(rules, game, base).ok_or("invalid air base")?;
            if !has_base_access(rules, game, actor, base, owner, plot)
                || occupancy(game, base) >= capacity
                || current_base == base
                || !game.board.distance(u.plot, plot).is_some_and(|distance| {
                    distance <= required_unit_definition(rules, &u.kind).movement.max(0) as u32 * 2
                })
            {
                return Err("rebase capacity, access or range failed".into());
            }
            Ok(FlightPlan {
                unit,
                plot,
                aircraft: Aircraft { base, patrol: None },
                settlement: FlightSettlement::Flight,
            })
        }
        Command::Patrol { unit, plot } => {
            let (u, base) = ready_based_aircraft(rules, game, actor, unit)?;
            let home = patrol_origin(rules, game, unit, base, || {
                accessible_base_plot(rules, game, actor, base)
            })
            .ok_or("unit is not a based aircraft")?;
            let definition = required_unit_definition(rules, &u.kind);
            if definition.class != UnitClass::AirFighter
                || !player.visible.contains(&plot)
                || !patrol_territory_allowed(game, actor, plot)
                || !game
                    .board
                    .distance(home, plot)
                    .is_some_and(|d| d <= definition.movement.max(0) as u32)
            {
                return Err(
                    "fighter patrol needs a visible owned, neutral or allied destination in range"
                        .into(),
                );
            }
            Ok(FlightPlan {
                unit,
                plot,
                aircraft: Aircraft {
                    base,
                    patrol: Some(plot),
                },
                settlement: FlightSettlement::Flight,
            })
        }
        Command::ReturnToBase { unit } => {
            let base = recall_base(rules, game, actor, unit)?;
            let plot = accessible_base_plot(rules, game, actor, base)
                .ok_or("aircraft's airbase is inaccessible")?;
            Ok(FlightPlan {
                unit,
                plot,
                aircraft: Aircraft { base, patrol: None },
                settlement: FlightSettlement::Recall,
            })
        }
        _ => unreachable!("flight preparation requires a flight command"),
    }
}

pub(crate) fn apply_flight(rules: &Ruleset, game: &mut Game, plan: FlightPlan) -> Vec<String> {
    match plan.settlement {
        FlightSettlement::StockRebase => {
            settle_stock_rebase(rules, game, plan.unit, plan.plot, plan.aircraft);
        }
        FlightSettlement::Flight | FlightSettlement::Recall => {
            let spend_movement = matches!(plan.settlement, FlightSettlement::Flight);
            let recovery_eligible =
                spend_movement && crate::tactics::heals_after_attack(game, plan.unit);
            let u = game.units.relocate(plan.unit, plan.plot).unwrap();
            u.recovery_eligible = Some(recovery_eligible);
            u.mark_activity();
            if spend_movement {
                u.movement = crate::MovementPoints::ZERO;
            }
            game.systems
                .air
                .pair_aircraft(rules, plan.unit, plan.aircraft);
        }
    }
    complete_operation(rules, game, Vec::new())
}

fn settle_stock_rebase(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    plot: PlotId,
    aircraft: Aircraft,
) {
    game.systems.air.pair_aircraft(rules, id, aircraft);
    if game.units.get(id).unwrap().plot != plot {
        if crate::diplomacy::border_expulsion::stock_aircraft_placement_valid(rules, game, id, plot)
        {
            crate::tactics::update_recovery_after_action(game, id);
            game.units.relocate(id, plot).unwrap().mark_activity();
        } else {
            // Pairing and readiness settle even if the formation cannot land.
            game.systems.air.record_failed_rebase_landing(id, plot);
        }
    }
    finish_stock_rebase(game.units.get_mut(id).unwrap());
}

fn finish_stock_rebase(unit: &mut Unit) {
    unit.standing_order = StandingOrder::Waiting {
        activity: WaitingActivity::Heal,
        operation: None,
    };
    unit.movement = crate::MovementPoints::ZERO;
}

fn settle_plotless_stock_rebase(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    plot: PlotId,
    aircraft: Aircraft,
) {
    game.systems.air.pair_aircraft(rules, id, aircraft);
    let unit = game.units.unplaced(id).unwrap();
    let owner = unit.owner;
    let readiness = unit.readiness.unwrap_or_else(|| UnplacedUnitReadiness {
        movement: crate::query::unplaced_movement_allowance(rules, game, id, unit),
        attacks_remaining: crate::tactics::attacks_per_turn_with_promotions(
            game,
            unit.promotion_progress()
                .map(|progress| &progress.promotions),
        ),
    });
    if rebase::unplaced_landing(rules, game, unit, plot) {
        // The stock path commits placement before accessing the missing origin.
        // Retain that committed placement and finish the move without origin effects.
        let level = game.units.place_unplaced_aircraft(id, plot, readiness);
        game.players.get_mut(owner).unwrap().units.push(id);
        game.systems.tactics.promotion_levels.insert(id, level);
        crate::tactics::update_recovery_after_action(game, id);
        let unit = game.units.get_mut(id).unwrap();
        unit.mark_activity();
        finish_stock_rebase(unit);
    } else {
        // The pairing takes effect even when the destination declines placement.
        game.units.unplaced_mut(id).unwrap().readiness = Some(UnplacedUnitReadiness {
            movement: crate::MovementPoints::ZERO,
            ..readiness
        });
    }
}

pub(crate) fn relocate_annexed_aircraft(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    events: &mut Vec<String>,
) {
    if let Some(Aircraft {
        base: Base::Carrier(parent),
        ..
    }) = game.systems.air.aircraft.get(&id)
        && let Some(plot) = game.units.get(*parent).filter(|u| u.hp > 0).map(|u| u.plot)
    {
        game.units.relocate(id, plot).unwrap().resume_attention();
        game.systems.air.aircraft.get_mut(&id).unwrap().patrol = None;
        game.systems.air.clear_failed_rebase_landing(id);
    } else if let Some((base, plot)) = rebase::StockRebase::forced_from_position(rules, game, id) {
        settle_stock_rebase(rules, game, id, plot, Aircraft { base, patrol: None });
        events.push("An aircraft was displaced after a tile was annexed".into());
    } else {
        events.push("Air base overrun".into());
        crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, id);
    }
}

pub(crate) struct StrikePlan {
    actor: PlayerId,
    unit: UnitId,
    target: StrikePrimary,
    plot: PlotId,
}

pub(crate) fn prepare_strike(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    target: Target,
) -> Result<StrikePlan, String> {
    let player = game
        .players
        .get(actor)
        .filter(|p| p.alive)
        .ok_or("unknown or eliminated player")?;
    if combat::stock_conventional(rules) {
        let facts = decision::Facts::borrowed(game, actor, false).ok_or("unknown player")?;
        let query = combat::StrikeQuery::new(rules, facts, unit)?;
        let (plot, target) = query.stock_target(target)?;
        return Ok(StrikePlan {
            actor,
            unit,
            target,
            plot,
        });
    }
    let u = ready_for_air_attack(rules, game, actor, unit)?;
    let target = StrikeTarget::from_alias(target).ok_or("plot targets require stock Air Attack")?;
    let (owner, plot) = target_info(game, target).ok_or("missing strike target")?;
    if u.attacks_remaining == 0
        || !crate::systems::is_at_war(game, actor, owner)
        || !player.visible.contains(&plot)
        || !game.board.distance(u.plot, plot).is_some_and(|d| {
            d <= required_unit_definition(rules, &u.kind).range
                + crate::tactics::range_bonus(rules, game, unit)
        })
        || matches!(target, StrikeTarget::Unit(id) if !crate::visibility::unit_visible(rules, game, actor, id) || !crate::tactics::support_attack_allowed(rules, game, unit, id))
        || matches!(target, StrikeTarget::Unit(id) if !combat::strike_target_allowed(rules, game, actor, unit, id))
        || matches!(target, StrikeTarget::District(id) if !game.districts.get(id).and_then(|district| district.fortification.as_ref()).is_some_and(|fort| fort.inner_hp > 0))
    {
        return Err("invalid strike target or range".into());
    }
    Ok(StrikePlan {
        actor,
        unit,
        target: StrikePrimary::Entity(target),
        plot,
    })
}

pub(crate) fn apply_strike(rules: &Ruleset, game: &mut Game, plan: StrikePlan) -> Vec<String> {
    use StrikeTarget as Target;
    let StrikePlan {
        actor,
        unit,
        target,
        plot,
    } = plan;
    let mut combat_events = Vec::new();
    research_boosts::record(
        game,
        actor,
        ResearchEvent::Occurred(Historical::AircraftUsedInCombat),
    );
    let class = required_unit_definition(rules, &game.units.get(unit).unwrap().kind).class;
    let fighter = class == UnitClass::AirFighter;
    let stock = combat::stock_conventional(rules);
    let patrolling = stock && deployed(game, unit);
    // Admission is complete: spend the initiating order even when intercepted or diverted.
    crate::tactics::update_recovery_after_action(game, unit);
    let u = game.units.get_mut(unit).unwrap();
    u.attacks_remaining -= 1;
    let standing_order = u.standing_order;
    u.mark_attack();
    if patrolling {
        u.standing_order = standing_order;
    }
    let target_unit = match target {
        StrikePrimary::Entity(Target::Unit(id)) => Some(id),
        _ => None,
    };
    if !stock
        || target_unit.is_some()
        || matches!(target, StrikePrimary::GreatPerson(_))
        || crate::tactics::attack_finishes_movement(game, unit)
    {
        let participants: Vec<_> = if stock {
            crate::tactics::movement_participants(game, unit).collect()
        } else {
            vec![unit]
        };
        for id in participants {
            game.units.get_mut(id).unwrap().movement = crate::MovementPoints::ZERO;
        }
    }
    let reactions = stock.then(|| combat::Reactions::roll(rules, game, unit, plot, target_unit));
    let target = match target {
        StrikePrimary::Entity(target) => target,
        StrikePrimary::GreatPerson(person) => {
            combat::strike_great_person(
                rules,
                game,
                unit,
                person,
                plot,
                reactions.expect("stock Great Person strike"),
                &mut combat_events,
            );
            return complete_operation(rules, game, combat_events);
        }
        StrikePrimary::Location => {
            pillage::apply_stock_location(
                rules,
                game,
                actor,
                unit,
                plot,
                reactions.expect("stock location strike"),
                &mut combat_events,
            );
            return complete_operation(rules, game, combat_events);
        }
    };
    let dogfight = matches!(target, Target::Unit(id) if required_unit_definition(rules, &game.units.get(id).unwrap().kind).domain == Domain::Air);
    let diverted = !stock
        && intercept(
            rules,
            game,
            actor,
            unit,
            plot,
            target_unit,
            &mut combat_events,
        )
        .fighter;
    if !stock && dogfight && !diverted && game.units.contains(unit) {
        if let Target::Unit(id) = target {
            combat::dogfight(rules, game, unit, id, true, &mut combat_events);
        }
    } else if let Some(u) = game.units.get(unit).filter(|_| !(fighter && diverted)) {
        let killer = crate::engine::defeat::Killer::unit(game, unit);
        let attacker_owner = u.owner;
        // Read the defender's current owner after interception and its defeat callbacks.
        let defender_owner = target_info(game, target).unwrap().0;
        let stats = crate::query::unit_stats(rules, game, unit).unwrap();
        let definition = required_unit_definition(rules, &u.kind);
        let (attack, attack_base, method) = if stock && dogfight {
            (
                stats.melee,
                definition.melee,
                crate::tactics::AttackMethod::AirInterception,
            )
        } else if stock && stats.ranged == stats.bombard {
            (
                stats.melee,
                definition.melee,
                crate::tactics::AttackMethod::Melee,
            )
        } else if if stock {
            stats.ranged > stats.bombard
        } else {
            fighter
        } {
            (
                stats.ranged,
                definition.ranged,
                crate::tactics::AttackMethod::AirRanged,
            )
        } else {
            (
                stats.bombard,
                definition.bombard,
                crate::tactics::AttackMethod::AirBombard,
            )
        };
        let ctx = crate::tactics::CombatContext {
            opponent: Some(target.into()),
            attacking: true,
            method,
            from: u.plot,
            to: plot,
        };
        let target_site = match target {
            Target::City(id) => Some(FortifiedSiteId::City(id)),
            Target::District(id) => Some(FortifiedSiteId::District(id)),
            Target::Unit(_) => None,
        }
        .map(|site| fortifications::site(rules, game, site).unwrap());
        let unit_experience = match target {
            Target::Unit(id) => {
                use crate::tactics::{AttackMethod, unit_experience_strength};
                let defender = game.units.get(id).unwrap();
                let defender_definition = required_unit_definition(rules, &defender.kind);
                let method = if defender_definition.domain == Domain::Air {
                    AttackMethod::Melee
                } else if definition.ranged > definition.bombard {
                    AttackMethod::Ranged
                } else if definition.bombard > definition.ranged {
                    AttackMethod::Bombard
                } else {
                    AttackMethod::Melee
                };
                Some((
                    id,
                    unit_experience_strength(game, unit, u, definition, method),
                    unit_experience_strength(
                        game,
                        id,
                        defender,
                        defender_definition,
                        AttackMethod::Melee,
                    ),
                    method != AttackMethod::Melee,
                ))
            }
            _ => None,
        };
        let opponent_kind = game.players.get(defender_owner).unwrap().kind;
        let (shared_attack, shared_defense) = if stock {
            (
                crate::civilization::enkidu::recipient(rules, game, unit, defender_owner),
                target_unit
                    .and_then(|id| crate::civilization::enkidu::recipient(rules, game, id, actor)),
            )
        } else {
            (None, None)
        };
        let diplomacy = match target {
            Target::Unit(_) => combat::diplomatic_strength(game, actor, defender_owner),
            Target::City(_) | Target::District(_) => {
                crate::query::diplomatic_combat_bonus(game, actor, defender_owner)
                    + crate::diplomacy::alliance_combat_bonus(game, actor, defender_owner)
            }
        };
        let target_modifier = match (class, target) {
            (UnitClass::AirFighter, Target::City(_) | Target::District(_)) => -17,
            (UnitClass::AirBomber, Target::Unit(id))
                if required_unit_definition(rules, &game.units.get(id).unwrap().kind).domain
                    == Domain::Land =>
            {
                -17
            }
            _ => 0,
        };
        let attack = attack
            + target_modifier
            + diplomacy
            + crate::tactics::combat_modifier(rules, game, unit, &ctx);
        let attack = reactions.as_ref().map_or_else(
            || attack.into(),
            |reactions| {
                let unwounded = attack + crate::query::unit_injury_penalty(rules, game, unit, u);
                let initial = combat::with_injury(rules, game, unit, unwounded.into(), 0);
                combat::with_injury(rules, game, unit, initial, reactions.damage())
            },
        );
        let direct_aa = target_unit
            .filter(|_| stock)
            .and_then(|id| combat::direct_aa_strength(rules, game, id));
        let defense = match target {
            Target::Unit(id) => {
                let defense_ctx = crate::tactics::CombatContext {
                    opponent: Some(crate::engine::AttackTarget::Unit(unit)),
                    attacking: false,
                    ..ctx
                };
                if stock {
                    combat::stock_direct_defense(rules, game, id, &defense_ctx, direct_aa)
                } else {
                    (combat::strike_defense(rules, game, id)
                        + combat::diplomatic_strength(game, defender_owner, actor)
                        + crate::tactics::combat_modifier(rules, game, id, &defense_ctx))
                    .into()
                }
            }
            Target::City(id) => crate::tactics::city_defense_in_combat(rules, game, id, unit, &ctx),
            Target::District(id) => fortifications::district_defense(rules, game, id).into(),
        };
        let rolled_damage = if let Some(id) = target_unit {
            let defender = game.units.get(id).unwrap();
            let definition = required_unit_definition(rules, &defender.kind);
            let base = if stock {
                direct_aa.unwrap_or_else(|| {
                    crate::query::unit_base_melee_defense(game, defender, definition)
                })
            } else {
                // Authored Support units take fixed damage under the legacy exchange.
                i32::from(definition.class != UnitClass::Support)
            };
            combat::roll_unit_damage(&mut game.rng.gameplay, attack, defense, base)
        } else {
            let roll = roll_damage_base(&mut game.rng.gameplay);
            CombatDamageRoll::from_fixed_strengths(attack, defense, roll)
        };
        let counterattack = target_unit
            .filter(|&id| {
                stock
                    && (required_unit_definition(rules, &game.units.get(id).unwrap().kind).class
                        == UnitClass::AirFighter
                        || direct_aa.is_some())
            })
            .map_or(0, |_| {
                combat::roll_unit_damage(&mut game.rng.gameplay, defense, attack, attack_base)
                    .against_unit()
            });
        let attacker_damage = CombatResultDamage::unit(
            u.hp,
            counterattack + reactions.as_ref().map_or(0, combat::Reactions::damage),
        );
        let wall_amount = target_site
            .as_ref()
            .filter(|site| stock || site.remaining > 0)
            .map(|_| {
                let roll = roll_damage_base(&mut game.rng.gameplay);
                CombatDamageRoll::from_fixed_strengths(attack, defense, roll)
            });
        let damage = rolled_damage.against_unit();
        let defender_lost = matches!(target, Target::Unit(id) if game.units.get(id).is_some_and(|u| u.hp <= damage));
        let location = match target {
            Target::City(_) => crate::diplomacy::BattleLocation::CityCenter {
                target_plot: plot,
                city_owner: defender_owner,
            },
            _ => crate::diplomacy::BattleLocation::Plot(plot),
        };
        crate::diplomacy::record_battle(
            rules,
            game,
            actor,
            defender_owner,
            location,
            false,
            defender_lost,
        );
        let defender_damage = match target {
            Target::Unit(id) => {
                let defender = game.units.get_mut(id).unwrap();
                let result = CombatResultDamage::unit(defender.hp, damage);
                defender.hp -= damage;
                if dogfight {
                    mark_patrol_combat(game, id);
                    mark_patrol_combat(game, unit);
                    research_boosts::record(
                        game,
                        defender_owner,
                        ResearchEvent::Occurred(Historical::AircraftUsedInCombat),
                    );
                }
                if let Some(reactions) = reactions {
                    reactions.apply(
                        rules,
                        game,
                        unit,
                        Some((id, counterattack)),
                        &mut combat_events,
                    );
                } else {
                    crate::npc::on_unit_combat(rules, game, unit, id);
                }
                if game.units.get(id).unwrap().hp <= 0 {
                    crate::engine::defeat::resolve(rules, game, id, &killer, &mut combat_events);
                    if fighter {
                        research_boosts::record(
                            game,
                            actor,
                            ResearchEvent::Occurred(Historical::FighterKill),
                        );
                    }
                }
                result
            }
            Target::City(_) | Target::District(_) => {
                let site = target_site.as_ref().unwrap();
                if let Some(reactions) = reactions {
                    reactions.apply(rules, game, unit, None, &mut combat_events);
                }
                let result = fortifications::damage_rolled(
                    rules,
                    game,
                    site.id,
                    Some((attacker_owner, ctx.method)),
                    fortifications::Damage {
                        inner_amount: Some(rolled_damage),
                        wall_amount: wall_amount.filter(|_| site.remaining > 0),
                        wall_percent: if fighter { 50 } else { 100 },
                        bypass: false,
                        full_inner: false,
                        melee: false,
                    },
                );
                CombatResultDamage::inner(site.inner_max, site.inner_hp, result.inner_damage)
            }
        };
        if let Some((id, attack_strength, defense_strength, ranged)) = unit_experience {
            combat::xp(
                rules,
                game,
                id,
                shared_defense,
                crate::tactics::Experience::Unit {
                    own_strength: defense_strength,
                    enemy_strength: attack_strength,
                    ranged,
                    initiated: false,
                    defeated_enemy: false,
                    opponent: game.players.get(actor).unwrap().kind,
                },
            );
            combat::xp(
                rules,
                game,
                unit,
                shared_attack,
                crate::tactics::Experience::Unit {
                    own_strength: attack_strength,
                    enemy_strength: defense_strength,
                    ranged,
                    initiated: true,
                    defeated_enemy: defender_lost,
                    opponent: opponent_kind,
                },
            );
        } else {
            combat::xp(
                rules,
                game,
                unit,
                shared_attack,
                crate::tactics::Experience::CityAttack {
                    reduced_to_zero: false,
                    already_zero: target_site.unwrap().inner_hp <= 0,
                    opponent: opponent_kind,
                },
            );
        }
        record_stock_combat(
            game,
            plot,
            [actor, defender_owner],
            [attacker_damage, defender_damage],
        );
        use crate::diplomacy::BattleParticipant;
        let defender = match target {
            Target::Unit(id) => BattleParticipant::Unit {
                owner: defender_owner,
                killed: !game.units.contains(id),
            },
            Target::City(_) | Target::District(_) => BattleParticipant::District(defender_owner),
        };
        crate::diplomacy::record_stock_battle(
            rules,
            game,
            plot,
            BattleParticipant::Unit {
                owner: actor,
                killed: !game.units.contains(unit),
            },
            defender,
            false,
        );
    }
    complete_operation(rules, game, combat_events)
}

pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    if matches!(
        cmd,
        Command::Rebase { .. } | Command::Patrol { .. } | Command::ReturnToBase { .. }
    ) {
        return prepare_flight(rules, game, actor, cmd).map(|_| ());
    }
    if let Command::Strike { unit, target } = *cmd {
        return prepare_strike(rules, game, actor, unit, target).map(|_| ());
    }
    if let Command::Launch {
        launcher,
        device,
        plot,
    } = *cmd
    {
        return prepare_launch(rules, game, actor, launcher, device, plot).map(|_| ());
    }
    game.players
        .get(actor)
        .filter(|p| p.alive)
        .ok_or("unknown or eliminated player")?;
    match cmd {
        Command::Pillage { unit, target } => {
            prepare_pillage(rules, game, actor, *unit, target.clone()).map(|_| ())
        }
        Command::Airlift {
            unit,
            airport,
            plot,
        } => airlift::validate(rules, game, actor, *unit, *airport, *plot),
        Command::CleanFallout { unit } => {
            prepare_clean_fallout(rules, game, actor, *unit).map(|_| ())
        }
        Command::Rebase { .. } | Command::Patrol { .. } | Command::ReturnToBase { .. } => {
            unreachable!("flight has a prepared operation")
        }
        Command::Strike { .. } => unreachable!("strike has a prepared operation"),
        Command::Launch { .. } => unreachable!("launch has a prepared operation"),
    }
}
pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    if let Command::Pillage { unit, target } = &cmd {
        return match prepare_pillage(rules, game, actor, *unit, target.clone()) {
            Ok(plan) => apply_pillage(rules, game, plan),
            Err(error) => vec![error],
        };
    }
    if let Command::Airlift {
        unit,
        airport,
        plot,
    } = cmd
    {
        return match prepare_airlift(rules, game, actor, unit, airport, plot) {
            Ok(plan) => apply_airlift(rules, game, plan),
            Err(error) => vec![error],
        };
    }
    if matches!(
        cmd,
        Command::Rebase { .. } | Command::Patrol { .. } | Command::ReturnToBase { .. }
    ) {
        return match prepare_flight(rules, game, actor, &cmd) {
            Ok(plan) => apply_flight(rules, game, plan),
            Err(error) => vec![error],
        };
    }
    if let Command::Strike { unit, target } = cmd {
        return match prepare_strike(rules, game, actor, unit, target) {
            Ok(plan) => apply_strike(rules, game, plan),
            Err(error) => vec![error],
        };
    }
    if let Command::Launch {
        launcher,
        device,
        plot,
    } = cmd
    {
        return match prepare_launch(rules, game, actor, launcher, device, plot) {
            Ok(plan) => apply_launch(rules, game, plan),
            Err(error) => vec![error],
        };
    }
    let Command::CleanFallout { unit } = cmd else {
        unreachable!("air operation has a prepared operation");
    };
    match prepare_clean_fallout(rules, game, actor, unit) {
        Ok(plan) => apply_clean_fallout(rules, game, plan),
        Err(error) => vec![error],
    }
}

fn complete_operation(rules: &Ruleset, game: &mut Game, mut events: Vec<String>) -> Vec<String> {
    events.extend(reconcile(rules, game));
    events.push("air operation completed (approximate rules)".into());
    events
}
pub(crate) fn aa_strength(rules: &Ruleset, u: &Unit) -> i32 {
    match u.kind.as_str() {
        "anti_air_gun" => 90,
        "mobile_sam" => 100,
        "battleship" => 70,
        "missile_cruiser" => 110,
        "destroyer" => 90,
        _ => {
            if rules
                .units
                .get_kind(&u.kind)
                .is_some_and(|d| d.class == UnitClass::GiantDeathRobot)
            {
                90
            } else {
                0
            }
        }
    }
}

/// Synchronizes cargo and recalls patrols that lose access to their airspace.
pub fn reconcile(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let mut events = Vec::new();
    reconcile_with_changes(rules, game, &mut events);
    events
}

pub(crate) fn reconcile_with_changes(
    rules: &Ruleset,
    game: &mut Game,
    events: &mut Vec<String>,
) -> bool {
    let stock = rebase::stock(rules);
    let owners = &mut game.systems.air.airstrip_owners;
    let owners_before = owners.len();
    owners.retain(|&plot, _| game.board.get(plot).is_some_and(is_airstrip));
    let mut changed = owners.len() != owners_before;
    let (occupied_aerodromes, evacuated) = if stock {
        (BTreeSet::new(), false)
    } else {
        evacuate_authored_airfields(rules, game)
    };
    changed |= evacuated;
    let ids: Vec<_> = game.systems.air.aircraft.keys().copied().collect();
    let mut occupied: BTreeMap<Base, usize> = BTreeMap::new();
    for id in ids {
        let a = game.systems.air.aircraft[&id].clone();
        let Some(owner) = game.units.registered_owner(id) else {
            game.systems.air.unpair_aircraft(id);
            changed = true;
            continue;
        };
        if stock && !matches_installed_base(game, id, a.base) {
            // Removing or replacing an Airstrip leaves its aircraft paired to
            // the original owner and plot, outside the live installation sweep.
            continue;
        }
        let accessible_base =
            base_details(rules, game, a.base, stock).filter(|&(base_owner, plot, _)| {
                if stock {
                    owner_access(owner, base_owner)
                } else if matches!(a.base, Base::Aerodrome(_)) {
                    // An Aerodrome gained during evacuation was already checked
                    // as a destination. Neither transition moves surface units.
                    owner_access(owner, base_owner) && !occupied_aerodromes.contains(&a.base)
                } else {
                    has_base_access(rules, game, owner, a.base, base_owner, plot)
                }
            });
        match accessible_base {
            Some((_, p, capacity)) => {
                let Some(u) = game.units.get(id) else {
                    // The parent of a plotless aircraft still owns its
                    // slot, but reconciliation cannot transport it on the map.
                    continue;
                };
                if !stock {
                    let count = occupied.entry(a.base).or_default();
                    if *count >= capacity {
                        remove_unit(rules, game, id);
                        events.push("aircraft lost after air base capacity reduction".into());
                        changed = true;
                        continue;
                    }
                    *count += 1;
                }
                if a.patrol.is_some_and(|plot| {
                    (!patrol_territory_allowed(game, owner, plot)
                        && !(stock
                            && crate::diplomacy::border_expulsion::stock_aircraft_placement_valid(
                                rules, game, id, plot,
                            )))
                        || matches!(a.base, Base::Carrier(_))
                            && !game.board.distance(p, plot).is_some_and(|d| {
                                d <= rules
                                    .units
                                    .get_kind(&u.kind)
                                    .expect("no entry found for key")
                                    .movement
                                    .max(0) as u32
                            })
                }) {
                    let u = game.units.relocate(id, p).unwrap();
                    u.recovery_eligible = Some(false);
                    u.mark_activity();
                    game.systems.air.aircraft.get_mut(&id).unwrap().patrol = None;
                    changed = true;
                } else if a.patrol.is_none() {
                    if let Some(destination) = game.systems.air.failed_rebase_landing(id) {
                        if !matches!(a.base, Base::Carrier(_)) || destination == p {
                            continue;
                        }
                        game.systems.air.clear_failed_rebase_landing(id);
                        changed = true;
                    }
                    // A carried aircraft follows its moving parent without breaking rest.
                    if u.plot != p {
                        game.units.relocate(id, p).unwrap();
                        changed = true;
                    }
                }
            }
            None => {
                remove_unit(rules, game, id);
                events.push("aircraft lost with air base".into());
                changed = true;
            }
        }
    }
    let unbased: Vec<_> = game
        .units
        .iter()
        .filter(|(id, u)| {
            rules
                .units
                .get_kind(&u.kind)
                .is_some_and(|d| d.domain == Domain::Air)
                && !game.systems.air.aircraft.contains_key(id)
        })
        .map(|(id, u)| (id, u.owner, u.plot))
        .collect();
    for (id, owner, plot) in unbased {
        if let Some(base) = bases(rules, game, owner).into_iter().find(|b| {
            base_info(rules, game, *b).is_some_and(|(_, p, n)| p == plot && occupancy(game, *b) < n)
        }) {
            game.systems
                .air
                .pair_aircraft(rules, id, Aircraft { base, patrol: None });
        } else {
            remove_unit(rules, game, id);
            events.push("unbased aircraft lost: no available air slot".into());
        }
        changed = true;
    }
    changed
}
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let events = reconcile(rules, game);
    if rebase::stock(rules) {
        settle_stock_airfields(rules, game, actor, |_, _| {});
    }
    settle_arsenal_maintenance(rules, game, actor);
    apply_fallout_damage(rules, game, actor);
    events
}

pub(crate) fn settle_arsenal_maintenance(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let maintenance = arsenal_gold_maintenance(rules, game, actor);
    if let Some(p) = game.players.get_mut(actor) {
        p.gold.add_cents(-maintenance);
    }
}

pub(crate) fn arsenal_gold_maintenance(rules: &Ruleset, game: &Game, actor: PlayerId) -> i64 {
    let Some(arsenal) = game.systems.air.arsenals.get(&actor) else {
        return 0;
    };
    let discount: i32 = crate::ordinary_content::active_policy_effects(rules, game, actor)
        .filter_map(|effect| match effect {
            crate::ordinary_content::PolicyEffect::NuclearMaintenanceDiscount(percent) => {
                Some(percent)
            }
            _ => None,
        })
        .sum();
    (i64::from(arsenal.nuclear) * 1400 + i64::from(arsenal.thermonuclear) * 1600)
        * i64::from(100 - discount.clamp(0, 100))
        / 100
}

pub(crate) fn apply_fallout_damage(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let Some(player) = game.players.get(actor) else {
        return;
    };
    let mut units = player.units.clone();
    units.sort_unstable();
    for id in units {
        apply_unit_fallout(rules, game, id);
    }
}

const FALLOUT_DAMAGE: i32 = 50;

fn exposed_to_fallout(game: &Game, plot: PlotId, stock: bool) -> bool {
    (!stock || game.board.get(plot).is_some()) && fallout_at(game, plot)
}

/// Apply stock Fallout to standalone Great People and report whether anyone died.
pub(crate) fn apply_great_people_fallout(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
) -> bool {
    let mut casualty = false;
    for index in 0..game.systems.culture.people.len() {
        let person = &game.systems.culture.people[index];
        if person.owner != owner || person.charges == 0 {
            continue;
        }
        let Some((plot, _)) = person.on_map() else {
            continue;
        };
        if exposed_to_fallout(game, plot, true) {
            let index = index as u32;
            crate::culture::block_person_recovery(game, index);
            let (_, killed) =
                crate::culture::damage_standalone_person(rules, game, index, FALLOUT_DAMAGE);
            casualty |= killed;
        }
    }
    casualty
}

pub(crate) fn apply_unit_fallout(rules: &Ruleset, game: &mut Game, id: UnitId) -> bool {
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let Some(unit) = game.units.get(id) else {
        return false;
    };
    let plot = if unit.kind == "spy" {
        crate::espionage::deployed_plot(game, id)
    } else {
        Some(unit.plot)
    };
    if !plot.is_some_and(|plot| exposed_to_fallout(game, plot, stock)) {
        return false;
    }
    let unit = game.units.get_mut(id).unwrap();
    unit.recovery_eligible = Some(false);
    if stock && unit.kind == "giant_death_robot" {
        return false;
    }
    unit.hp -= FALLOUT_DAMAGE;
    if unit.hp > 0 {
        return false;
    }
    if stock {
        crate::lifecycle::mark_environmental_casualty(rules, game, id);
    } else {
        remove_unit(rules, game, id);
    }
    true
}

pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    if rules.id == crate::content::STOCK_RULESET_ID {
        let expired: Vec<_> = game
            .systems
            .air
            .fallout
            .iter()
            .filter_map(|(&plot, &until)| (until <= game.turn).then_some(plot))
            .chain(
                game.systems
                    .environment
                    .hazards
                    .iter()
                    .filter_map(|(&plot, hazard)| {
                        (hazard.fallout_until == game.turn).then_some(plot)
                    }),
            )
            .collect();
        for plot in expired {
            crate::resources::note_luxury_plot_change(game, plot);
        }
    }
    game.systems
        .air
        .fallout
        .retain(|_, until| *until > game.turn);
    reconcile(rules, game)
}
pub fn validate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    let stock = rebase::stock(rules);
    for (&plot, &owner) in &game.systems.air.airstrip_owners {
        if !game.players.contains(owner) || !game.board.get(plot).is_some_and(is_airstrip) {
            return Err("airstrip ownership references a missing improvement or player".into());
        }
    }
    let mut attached = BTreeSet::new();
    for &id in &game.systems.air.attachment_order {
        if !game.systems.air.aircraft.contains_key(&id) || !attached.insert(id) {
            return Err("invalid aircraft attachment order".into());
        }
    }
    if game
        .systems
        .air
        .failed_rebase_landings
        .keys()
        .any(|id| !game.systems.air.aircraft.contains_key(id))
    {
        return Err("failed Rebase landing references missing aircraft".into());
    }
    for (id, u) in game.units.iter() {
        if rules
            .units
            .get_kind(&u.kind)
            .is_some_and(|d| d.domain == Domain::Air)
            && !game.systems.air.aircraft.contains_key(&id)
        {
            return Err("aircraft missing typed basing state".into());
        }
    }
    for (&id, a) in &game.systems.air.aircraft {
        let (unit_owner, kind, unit_plot) = if let Some(unit) = game.units.get(id) {
            (unit.owner, &unit.kind, Some(unit.plot))
        } else if stock
            && let Some(unit) = game
                .units
                .unplaced(id)
                .filter(|unit| unit.upgrade.is_some() || unit.readiness.is_some())
        {
            (unit.owner, &unit.kind, None)
        } else {
            return Err("aircraft state references missing unit".into());
        };
        let (owner, p, n) = if stock && let Base::Airstrip(plot) = a.base {
            game.board
                .get(plot)
                .ok_or("aircraft references invalid base")?;
            (Some(unit_owner), plot, 3)
        } else {
            base_details(rules, game, a.base, stock).ok_or("aircraft references invalid base")?
        };
        let definition = rules.units.get_kind(kind).ok_or("invalid aircraft kind")?;
        let failed_landing = game.systems.air.failed_rebase_landing(id);
        if let Some(destination) = failed_landing
            && (!stock
                || a.patrol.is_some()
                || destination != p
                || unit_plot.is_none_or(|plot| plot == p))
        {
            return Err("invalid failed Rebase landing".into());
        }
        if definition.domain != Domain::Air
            || !owner_access(unit_owner, owner)
            || (!stock
                && (!base_access(rules, game, unit_owner, a.base) || occupancy(game, a.base) > n))
            || failed_landing.is_none()
                && unit_plot.is_some_and(|plot| a.patrol.unwrap_or(p) != plot)
        {
            return Err("invalid aircraft basing or capacity".into());
        }
        // A plotless replacement's deployment marker stays valid after its
        // parent moves. Only aircraft on the map are subject to patrol range.
        if let Some(patrol) = a.patrol
            && (definition.class != UnitClass::AirFighter
                || game.board.get(patrol).is_none()
                || unit_plot.is_some()
                    && !game
                        .board
                        .distance(p, patrol)
                        .is_some_and(|d| d <= definition.movement.max(0) as u32))
        {
            return Err("invalid fighter patrol".into());
        }
    }
    for (&p, &until) in &game.systems.air.fallout {
        if game.board.get(p).is_none() || until <= game.turn {
            return Err("invalid fallout lifetime or tile".into());
        }
    }
    for a in game.systems.air.arsenals.values() {
        if a.ivy && !a.manhattan || a.nuclear > 0 && !a.manhattan || a.thermonuclear > 0 && !a.ivy {
            return Err("nuclear inventory missing project prerequisites".into());
        }
    }
    if game
        .systems
        .air
        .arsenals
        .keys()
        .any(|p| !game.players.contains(*p))
    {
        return Err("arsenal references missing player".into());
    }
    Ok(())
}
pub fn install_rules(rules: &mut Ruleset) {
    wmd::install_rules(rules);
}
pub fn fallout_at(game: &Game, plot: PlotId) -> bool {
    game.systems
        .air
        .fallout
        .get(&plot)
        .is_some_and(|until| *until > game.turn)
        || crate::environment::has_fallout(game, plot)
}

pub(crate) fn clear_fallout(game: &mut Game, plot: PlotId) {
    crate::environment::clear_fallout(game, plot);
    game.systems.air.fallout.remove(&plot);
}

pub(crate) fn intact_airstrip(tile: &Plot) -> bool {
    tile.improvement
        .as_ref()
        .is_some_and(|i| i.kind == "airstrip" && !i.pillaged)
}

fn is_airstrip(tile: &Plot) -> bool {
    tile.improvement
        .as_ref()
        .is_some_and(|i| i.kind == "airstrip")
}

pub(crate) fn known_airstrip_site(tile: &Plot, actor: PlayerId) -> bool {
    tile.owner.is_none_or(|owner| owner == actor) && intact_airstrip(tile)
}

/// Record the base plots before captured infrastructure can change or disappear.
pub(crate) fn city_transfer_bases(
    rules: &Ruleset,
    game: &Game,
    city_id: CityId,
) -> BTreeMap<Base, PlotId> {
    if game.systems.air.aircraft.is_empty() {
        return BTreeMap::new();
    }
    let city = game.cities.get(city_id).unwrap();
    let stock = rebase::stock(rules);
    stock
        .then_some((Base::City(city_id), city.plot))
        .into_iter()
        .chain(city.districts.iter().filter_map(|&id| {
            game.districts
                .get(id)
                .filter(|district| district.kind == DistrictKind::Aerodrome)
                .map(|district| (Base::Aerodrome(id), district.plot))
        }))
        .chain(
            city.territory
                .iter()
                .copied()
                .filter(|&plot| {
                    game.board.get(plot).is_some_and(|tile| {
                        if stock {
                            is_airstrip(tile)
                                && airstrip_owner(rules, game, plot, tile) == Some(city.owner)
                        } else {
                            intact_airstrip(tile)
                        }
                    })
                })
                .map(|plot| (Base::Airstrip(plot), plot)),
        )
        .collect()
}

pub(crate) fn evacuate_destroyed_stock_bases(
    rules: &Ruleset,
    game: &mut Game,
    bases: &BTreeMap<Base, PlotId>,
) {
    evacuate_stock_bases(rules, game, bases, |_, _| {});
}

pub(crate) struct StockTransferAirBases {
    old_owner: PlayerId,
    district_parents: Vec<(Base, PlotId)>,
}

impl StockTransferAirBases {
    pub(crate) fn save(game: &Game, city: CityId, districts: &[DistrictSlotSite]) -> Option<Self> {
        if game.systems.air.aircraft.is_empty() {
            return None;
        }
        let state = game.cities.get(city).unwrap();
        let center = Base::City(city);
        let mut district_parents: Vec<_> = districts
            .iter()
            .filter_map(|&site| {
                let DistrictSlotSite::District(id) = site else {
                    return None;
                };
                let district = game.districts.get(id)?;
                let base = match district.kind {
                    DistrictKind::CityCenter => center,
                    DistrictKind::Aerodrome => Base::Aerodrome(id),
                    _ => return None,
                };
                Some((base, district.plot))
            })
            .collect();
        if !district_parents.iter().any(|&(base, _)| base == center) {
            // Older layouts can represent the City Center only through its city.
            district_parents.insert(0, (center, state.plot));
        }
        Some(Self {
            old_owner: state.owner,
            district_parents,
        })
    }

    pub(crate) fn evacuate(
        self,
        rules: &Ruleset,
        game: &mut Game,
        improvements: &[(PlotId, Improvement)],
    ) {
        let Self {
            old_owner,
            district_parents,
        } = self;
        let ordered_parents: Vec<_> = improvements
            .iter()
            .filter(|(_, improvement)| improvement.kind == "airstrip")
            .map(|&(plot, _)| (Base::Airstrip(plot), plot))
            .chain(district_parents)
            .collect();

        // Transfer keeps stable city and district IDs for placement, but none of
        // the departing installations are available to the forced rebase search.
        let excluded = ordered_parents.iter().copied().collect();
        evacuate_stock_bases_in_order(
            rules,
            game,
            &excluded,
            ordered_parents,
            // A removed Airstrip is still the parent of its old owner's aircraft.
            |game, id, _| game.units.registered_owner(id) == Some(old_owner),
            |_, _| {},
        );
    }
}

pub(crate) fn evacuate_transferred_bases(
    rules: &Ruleset,
    game: &mut Game,
    bases: BTreeMap<Base, PlotId>,
) {
    for (base, origin) in bases {
        // Check access after ownership changes. Capacity enforcement belongs to
        // ordinary reconciliation and pillage, not to the transfer itself.
        evacuate_base(rules, game, base, Some(origin), None);
    }
}

/// Stock bases retain their aircraft until their owner starts an activation.
/// Carrier destruction and removal of a city's infrastructure are separate.
pub(crate) fn settle_stock_airfields(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    ready: impl FnMut(&mut Game, UnitId),
) -> BTreeSet<UnitId> {
    let owned_bases: BTreeSet<_> = game
        .systems
        .air
        .aircraft
        .iter()
        .filter_map(|(&id, aircraft)| {
            (game.units.registered_owner(id) == Some(actor)
                && matches_installed_base(game, id, aircraft.base))
            .then_some(aircraft.base)
        })
        .collect();
    let affected = owned_bases
        .into_iter()
        .filter_map(|base| {
            if matches!(base, Base::Carrier(_)) {
                return None;
            }
            let (owner, plot, slots) = base_details(rules, game, base, true)?;
            (owner == Some(actor)
                && slots > 0
                && (base_info(rules, game, base).is_none()
                    || rebase::stock_occupied(rules, game, actor, plot)))
            .then_some((base, plot))
        })
        .collect();
    let relocated = evacuate_stock_bases(rules, game, &affected, ready);

    let captured: Vec<_> = game
        .systems
        .air
        .airstrip_owners
        .iter()
        .filter_map(|(&plot, &owner)| {
            if owner != actor
                || !game.board.get(plot).is_some_and(is_airstrip)
                || !rebase::stock_occupied(rules, game, actor, plot)
                || game
                    .cities
                    .iter()
                    .any(|(_, city)| city.territory.contains(&plot))
            {
                return None;
            }
            let occupier = game
                .units
                .ids_at_plot_in_entry_order(plot)
                .into_iter()
                .rev()
                .find_map(|id| {
                    let unit = game.units.get(id)?;
                    (unit.hp > 0 && !deployed(game, id)).then_some(unit.owner)
                })?;
            (occupier != owner).then_some((plot, occupier))
        })
        .collect();
    for (plot, occupier) in captured {
        game.systems.air.airstrip_owners.insert(plot, occupier);
        if let Some(ownership) = game.systems.improvement_ownership.get_mut(&plot) {
            ownership.owner = Some(occupier);
        }
        game.board
            .get_mut(plot)
            .unwrap()
            .improvement
            .as_mut()
            .unwrap()
            .pillaged = false;
        crate::research_boosts::plot_changed(game, plot);
    }
    relocated
}

fn evacuate_stock_bases(
    rules: &Ruleset,
    game: &mut Game,
    bases: &BTreeMap<Base, PlotId>,
    ready: impl FnMut(&mut Game, UnitId),
) -> BTreeSet<UnitId> {
    evacuate_stock_bases_in_order(
        rules,
        game,
        bases,
        bases.iter().map(|(&base, &plot)| (base, plot)),
        matches_installed_base,
        ready,
    )
}

fn evacuate_stock_bases_in_order(
    rules: &Ruleset,
    game: &mut Game,
    excluded: &BTreeMap<Base, PlotId>,
    ordered_parents: impl IntoIterator<Item = (Base, PlotId)>,
    matches_parent: impl Fn(&Game, UnitId, Base) -> bool,
    mut ready: impl FnMut(&mut Game, UnitId),
) -> BTreeSet<UnitId> {
    if excluded.is_empty() {
        return BTreeSet::new();
    }
    let mut aircraft: BTreeMap<Base, Vec<UnitId>> = BTreeMap::new();
    for (id, state) in game.systems.air.aircraft_in_attachment_order() {
        if excluded.contains_key(&state.base) && matches_parent(game, id, state.base) {
            aircraft.entry(state.base).or_default().push(id);
        }
    }
    let mut relocated = BTreeSet::new();
    for (base, origin) in ordered_parents {
        for id in aircraft.remove(&base).into_iter().flatten() {
            if game.units.registered_owner(id).is_none() {
                continue;
            }
            let placed = game.units.contains(id);
            ready(game, id);
            if let Some((base, plot)) =
                rebase::StockRebase::forced(rules, game, id, origin, excluded)
            {
                let aircraft = Aircraft { base, patrol: None };
                if placed {
                    settle_stock_rebase(rules, game, id, plot, aircraft);
                } else {
                    settle_plotless_stock_rebase(rules, game, id, plot, aircraft);
                }
                relocated.insert(id);
            } else {
                crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, id);
            }
        }
    }
    relocated
}

/// Pillaged bases evacuate aircraft to the nearest accessible slot within rebase
/// range. Stable aircraft/base order resolves ties; carrier loss is separate.
pub(crate) fn scatter_pillaged_base(rules: &Ruleset, game: &mut Game, base: Base) {
    if !rebase::stock(rules) && fixed_airfield(base) {
        evacuate_base_overflow(rules, game, base);
    }
}

fn evacuate_authored_airfields(rules: &Ruleset, game: &mut Game) -> (BTreeSet<Base>, bool) {
    let airfields: BTreeSet<_> = game
        .systems
        .air
        .aircraft
        .values()
        .filter_map(|a| fixed_airfield(a.base).then_some(a.base))
        .collect();
    let mut occupied_aerodromes = BTreeSet::new();
    let mut changed = false;
    for base in airfields {
        if matches!(base, Base::Airstrip(_)) {
            changed |= evacuate_base_overflow(rules, game, base);
        } else if let Some((Some(owner), plot, _)) = base_info(rules, game, base)
            && !has_base_access(rules, game, owner, base, Some(owner), plot)
        {
            occupied_aerodromes.insert(base);
            changed |= evacuate_base(rules, game, base, Some(plot), None);
        }
    }
    (occupied_aerodromes, changed)
}

fn evacuate_base_overflow(rules: &Ruleset, game: &mut Game, base: Base) -> bool {
    let capacity = base_info(rules, game, base).map_or(0, |(_, _, capacity)| capacity);
    let origin = match base {
        Base::Aerodrome(id) => game.districts.get(id).map(|d| d.plot),
        Base::Airstrip(plot) => Some(plot),
        _ => None,
    };
    evacuate_base(rules, game, base, origin, Some(capacity))
}

fn evacuate_base(
    rules: &Ruleset,
    game: &mut Game,
    base: Base,
    origin: Option<PlotId>,
    retained_capacity: Option<usize>,
) -> bool {
    let aircraft: Vec<_> = game
        .systems
        .air
        .aircraft
        .iter()
        .filter(|(_, a)| a.base == base)
        .map(|(id, _)| *id)
        .collect();
    let mut retained = 0;
    let mut changed = false;
    for id in aircraft {
        let accessible = game
            .units
            .get(id)
            .is_some_and(|u| base_access(rules, game, u.owner, base));
        if accessible && retained_capacity.is_none_or(|capacity| retained < capacity) {
            retained += 1;
            continue;
        }
        let Some(u) = game.units.get(id) else {
            continue;
        };
        let (owner, from, range) = (
            u.owner,
            origin.unwrap_or(u.plot),
            required_unit_definition(rules, &u.kind).movement.max(0) as u32 * 2,
        );
        let destination = bases(rules, game, owner)
            .into_iter()
            .filter_map(|b| {
                let (_, plot, capacity) = base_info(rules, game, b)?;
                let distance = game.board.distance(from, plot)?;
                (b != base && occupancy(game, b) < capacity && distance <= range)
                    .then_some((distance, b, plot))
            })
            .min();
        if let Some((_, destination, plot)) = destination {
            let u = game.units.relocate(id, plot).unwrap();
            retain_legacy_recovery_after_activity(u);
            u.mark_activity();
            u.movement = crate::MovementPoints::ZERO;
            let a = game.systems.air.aircraft.get_mut(&id).unwrap();
            a.base = destination;
            a.patrol = None;
        } else {
            remove_unit(rules, game, id);
        }
        changed = true;
    }
    changed
}
