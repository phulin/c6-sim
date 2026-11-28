//! Construction predicates shared by execution and player choices.
use super::*;
use crate::action_space::Availability;
use crate::civilization::{ContentAccess, infrastructure::DistrictAvailability};
use crate::engine::Currency;
use crate::environment::{
    RiverEdge, RiverNetwork, edges_sharing_river_vertex, flood_at, floodplain,
};
use crate::formation_production::{
    CityResourceTerms, needs_seaport_resource_fact, needs_seaport_resource_fact_with_unit,
};
use crate::geography::ContinentId;
use crate::hex::{Board, HexGeometry, RiverRegistration};
use crate::model::{BuildingKind, DistrictKind, Terrain as TileTerrain, WonderKind};
use crate::ordinary_content::WonderPlacement;
use crate::production::ConstructionStatus;
use crate::research::membership::{MembershipLookup, TechnologyId};
use crate::rules::{
    ProjectDef, WonderDef,
    compiled_construction::{AcquisitionPrerequisites, ConstructionCatalog},
    compiled_resources::{CompiledResources, ResourceConstruction},
};
use crate::space_race::{ExpeditionDestination, SpaceProject, expedition_destination};
use crate::unit_economy::{self, ResourcePayment};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

pub(crate) mod player;

const LAKE_BOUNDARY_UNCONFIRMED: &str = "Lake status depends on unexplored water connections";
const DAM_RIVER_UNCONFIRMED: &str = "Dam river availability depends on unexplored or fogged banks";
const DAM_SITE_UNAVAILABLE: &str = "No suitable location for Dam";
const DAM_WITHOUT_RIVER: &str = "Dam requires Floodplains registered to a river";
const DAM_WITHOUT_RIVER_NAME: &str = "Dam requires a named river";
const DAM_WITHOUT_TWO_RIVER_SIDES: &str = "Dam requires the same river on at least two sides";
const DAM_BLOCKED_ON_RIVER: &str = "Dam placement unavailable on this river";

/// River placement denials that may depend on unexplored or fogged banks.
pub(crate) fn dam_river_placement_denied(reason: &str) -> bool {
    matches!(
        reason,
        DAM_WITHOUT_RIVER
            | DAM_WITHOUT_RIVER_NAME
            | DAM_WITHOUT_TWO_RIVER_SIDES
            | DAM_BLOCKED_ON_RIVER
    )
}

pub(crate) fn can_afford_purchase(player: &Player, currency: Currency, cost: i32) -> bool {
    match currency {
        Currency::Gold => player.gold.cents() >= cost,
        Currency::Faith => player.faith.can_afford(cost),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PurchaseItem {
    Unit(UnitOrder),
    Building(BuildingKind),
    District(DistrictKind),
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PurchasePrices {
    pub gold: Option<i32>,
    pub faith: Option<i32>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct DistrictPurchaseTerms {
    currency: Currency,
    governor_percent: i32,
    city_percent: i32,
    #[serde(default)]
    speed_percent: u32,
}

impl DistrictPurchaseTerms {
    fn speed(self) -> u32 {
        // Legacy imported facts omit speed, matching Standard speed.
        if self.speed_percent == 0 {
            100
        } else {
            self.speed_percent
        }
    }

    fn stock_cost(self, production: i32, currency: Currency) -> Option<i32> {
        if self.currency != currency {
            return None;
        }
        // The stock owner cache already incorporates Game Speed and Start Era.
        let basis = ProductionBasis::new(production, 100, UnitFormation::Single, 0);
        Some(match currency {
            Currency::Gold => basis.gold_purchase(self.city_percent, None),
            Currency::Faith => {
                basis.district_faith_purchase(100i32.saturating_sub(self.city_percent))
            }
        })
    }

    fn cost(
        self,
        construction_cost: i32,
        currency: Currency,
        start_era: crate::setup::StartEra,
    ) -> Option<i32> {
        if self.currency != currency {
            return None;
        }
        if crate::district_pricing::uses_late_start_prices(start_era) {
            return Some(0);
        }
        let multiplier = match currency {
            Currency::Gold => 4,
            Currency::Faith => 2,
        };
        let base = construction_cost
            .saturating_mul(multiplier)
            .saturating_mul(self.governor_percent)
            / 100;
        let city_cost =
            (i64::from(base) * i64::from(self.city_percent) / 100).clamp(0, i64::from(i32::MAX));
        Some((city_cost * i64::from(self.speed()) / 100).clamp(0, i64::from(i32::MAX)) as i32)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum DistrictPurchaseSite {
    Placed(DistrictId),
    New {
        plot: PlotId,
        construction_cost: i32,
    },
}

pub(crate) struct DistrictPurchasePlan {
    pub(crate) currency_cost: i32,
    pub(crate) site: DistrictPurchaseSite,
}

fn district_purchase_terms(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
) -> Option<DistrictPurchaseTerms> {
    use crate::diplomacy::GovernorPurchaseCurrency;
    let currency = match crate::diplomacy::district_purchase_currency(game, city)? {
        GovernorPurchaseCurrency::Gold => Currency::Gold,
        GovernorPurchaseCurrency::Faith => Currency::Faith,
    };
    let retained = crate::civilization::complete::city_purchase_percent(game, city).saturating_sub(
        crate::government::purchase_discount(
            rules,
            game,
            game.cities.get(city)?.owner,
            currency == Currency::Faith,
        ),
    );
    Some(DistrictPurchaseTerms {
        currency,
        speed_percent: crate::environment::speed_percent(game),
        governor_percent: crate::diplomacy::district_purchase_cost_percent(game, city),
        city_percent: if crate::district_pricing::uses_stock_prices(rules) {
            retained
        } else {
            retained.max(0)
        },
    })
}

pub(super) fn truth_district_purchase_cost(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
    currency: Currency,
) -> Option<i32> {
    let Production::District { kind, plot, .. } = item else {
        return None;
    };
    let terms = district_purchase_terms(rules, game, city)?;
    if crate::district_pricing::uses_stock_prices(rules) {
        let price = crate::district_pricing::cost(rules, game, city, *kind, true)?;
        return terms.stock_cost(price, currency);
    }
    let locked = game
        .cities
        .get(city)?
        .districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .find(|d| {
            d.kind == *kind && d.plot == *plot && d.construction == ConstructionStatus::Placed
        });
    let price = match locked {
        Some(d) => d.construction_cost,
        None => crate::district_pricing::cost(rules, game, city, *kind, true)?,
    };
    terms.cost(price, currency, game.world.start_era)
}

/// A unit recruitment denial, serialized as the original reason string.
#[derive(Clone)]
pub struct RecruitmentDenial(RecruitmentDenialText);

#[derive(Clone)]
enum RecruitmentDenialText {
    Static(&'static str),
    Shared(Arc<str>),
}

impl RecruitmentDenial {
    fn from_static(reason: &'static str) -> Self {
        Self(RecruitmentDenialText::Static(reason))
    }

    pub fn as_str(&self) -> &str {
        match &self.0 {
            RecruitmentDenialText::Static(reason) => reason,
            RecruitmentDenialText::Shared(reason) => reason,
        }
    }
}

impl From<&str> for RecruitmentDenial {
    fn from(reason: &str) -> Self {
        Self(RecruitmentDenialText::Shared(reason.into()))
    }
}

impl From<String> for RecruitmentDenial {
    fn from(reason: String) -> Self {
        Self(RecruitmentDenialText::Shared(reason.into()))
    }
}

impl PartialEq for RecruitmentDenial {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for RecruitmentDenial {}

impl fmt::Display for RecruitmentDenial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for RecruitmentDenial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl Serialize for RecruitmentDenial {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for RecruitmentDenial {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::from)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CityConstructionFacts {
    pub extra_specialty_districts: u32,
    pub resource_retained_percent: Option<i32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_military_academy: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_seaport: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_ikanda: bool,
    #[serde(with = "recruitment_entries")]
    pub unit_recruitment: BTreeMap<UnitOrder, Result<(), RecruitmentDenial>>,
    pub building_restrictions: BTreeMap<BuildingKind, Result<(), String>>,
    pub project_restrictions: BTreeMap<ProjectKind, Result<(), String>>,
    #[serde(with = "price_entries")]
    pub prices: BTreeMap<PurchaseItem, PurchasePrices>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub district_purchase: Option<DistrictPurchaseTerms>,
    /// Own operational Aerodrome and City Center plots with free recruitment slots.
    pub air_deployment_plots: BTreeSet<PlotId>,
}

impl CityConstructionFacts {
    fn resource_terms(&self) -> CityResourceTerms {
        CityResourceTerms {
            retained_percent: self.resource_retained_percent.unwrap_or(100),
            has_military_academy: self.has_military_academy,
            has_seaport: self.has_seaport,
            has_ikanda: self.has_ikanda,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ConstructionFacts {
    #[serde(default, skip_serializing_if = "crate::setup::StartEra::is_ancient")]
    pub start_era: crate::setup::StartEra,
    #[serde(default)]
    pub district_pricing: Option<crate::district_pricing::Context>,
    /// Trade-capable unit types with room for recruitment in the assessed city.
    #[serde(default)]
    pub available_trade_recruitment: BTreeSet<UnitKind>,
    pub cities: BTreeMap<CityId, CityConstructionFacts>,
    pub protected_plots: BTreeSet<PlotId>,
    /// Owned and currently visible physical reservations, including inactive orders.
    #[serde(default)]
    pub wonder_sites: BTreeMap<PlotId, crate::model::WonderSite>,
    #[serde(default)]
    pub own_wonders_in_progress: BTreeMap<WonderKind, CityId>,
    #[serde(default)]
    pub revealed_resources: BTreeSet<Key>,
    /// Public completion claim keys, without builder identities or locations.
    pub completed_wonders: BTreeSet<WonderKind>,
    pub completed_wonders_known: bool,
    pub blocked_production: BTreeSet<PurchaseItem>,
    pub blocked_projects: BTreeSet<Key>,
    #[serde(default)]
    pub protected_features: BTreeSet<crate::congress::ClearableFeature>,
    pub original_capital_continent: Option<ContinentId>,
}

fn unit_gate(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    kind: &str,
    unit: Option<&UnitDef>,
    air_training: impl FnOnce() -> Result<(), &'static str>,
) -> Result<(), RecruitmentDenial> {
    let deny = RecruitmentDenial::from_static;
    let c = game.cities.get(city).ok_or_else(|| deny("unknown city"))?;
    let owner = c.owner;
    let required = unit.and_then(|d| d.required_local_building.as_deref());
    if kind == "military_engineer" && required == Some("armory") {
        // The stock prerequisite reads the Armory's own pillage state.
        let intact = c
            .districts
            .iter()
            .filter_map(|&id| game.districts.get(id))
            .any(|district| district.buildings.is_unpillaged("armory"));
        if !intact {
            return Err(deny("unit requires an intact Armory in this city"));
        }
    } else if let Some(required) = required
        .filter(|required| !crate::ordinary_content::has_building(rules, game, city, required))
    {
        let name = rules
            .buildings
            .get(required)
            .map_or(required, |d| d.name.as_str());
        return Err(format!("unit requires an operating {name} in this city").into());
    }
    if kind == "spy" && !crate::espionage::can_produce_spy_in_city(game, owner, city) {
        return Err(deny("spy capacity reached"));
    }
    if kind == "nihang" && !crate::diplomacy::citystate_unit_available(game, owner, kind) {
        return Err(deny("unit requires its city-state recruitment ability"));
    }
    if kind == "archaeologist" {
        crate::culture::archaeologist_recruitment_capacity(game, city).map_err(deny)?;
    } else if !crate::culture::unit_available(game, city, kind) {
        return Err(deny("unit requires its domain recruitment or building"));
    }
    if unit.is_some_and(|d| d.domain == Domain::Air) {
        air_training().map_err(deny)?;
    }
    Ok(())
}

fn wall_upgrade_gate(rules: &Ruleset, game: &Game, city: CityId) -> Result<(), &'static str> {
    if crate::fortifications::steel(game, game.cities.get(city).ok_or("unknown city")?.owner) {
        return Err("walls obsolete at Steel");
    }
    if crate::fortifications::missing(rules, game, city) > 0 {
        return Err("repair all outer defenses before upgrading walls");
    }
    Ok(())
}

fn building_gate(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    kind: &str,
    wall_upgrade: &OnceCell<Result<(), &'static str>>,
    has_lowlands: impl FnOnce() -> bool,
    has_river: impl Fn(PlotId) -> bool,
) -> Result<(), String> {
    if crate::fortifications::wall_family(rules, kind) {
        (*wall_upgrade.get_or_init(|| wall_upgrade_gate(rules, game, city)))?;
    }
    crate::ordinary_content::building_allowed_with_river(rules, game, city, kind, has_river)?;
    if kind == "flood_barrier" && !has_lowlands() {
        return Err("flood barrier requires unsubmerged coastal lowland territory".into());
    }
    if !crate::religion::worship_building_allowed(rules, game, city, kind) {
        return Err("worship building requires its selected belief".into());
    }
    Ok(())
}
fn building_definition<'r>(
    rules: &'r Ruleset,
    catalog: Option<&ConstructionCatalog<'_, 'r>>,
    kind: &BuildingKind,
) -> Option<&'r BuildingDef> {
    match catalog {
        Some(catalog) => catalog.building_definition(kind),
        None => rules.buildings.get(kind.as_str()),
    }
}

fn district_definition<'r>(
    rules: &'r Ruleset,
    catalog: Option<&ConstructionCatalog<'_, 'r>>,
    kind: &DistrictKind,
) -> Option<&'r DistrictDef> {
    match catalog {
        Some(catalog) => catalog.district_definition(kind),
        None => rules.districts.get(*kind),
    }
}

pub(crate) fn wonder_definition<'r>(
    rules: &'r Ruleset,
    catalog: Option<&ConstructionCatalog<'_, 'r>>,
    kind: &WonderKind,
) -> Option<&'r WonderDef> {
    match catalog {
        Some(catalog) => catalog.wonder_definition(kind),
        None => rules.wonders.get(kind.as_str()),
    }
}

fn project_definition<'r>(
    rules: &'r Ruleset,
    catalog: Option<&ConstructionCatalog<'_, 'r>>,
    kind: &ProjectKind,
) -> Option<&'r ProjectDef> {
    match catalog {
        Some(catalog) => catalog.project_definition(kind),
        None => rules.projects.get(kind.as_str()),
    }
}

fn project_gate(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    kind: &str,
    definition: Option<&ProjectDef>,
    power_project_available: impl FnOnce(&str) -> bool,
) -> Result<(), String> {
    if definition.is_some_and(|project| project.recovery.is_some()) {
        return crate::fortifications::recovery_gate(rules, game, city);
    }
    crate::civilization::complete::validate_project(rules, game, city, kind)?;
    let city_state = game.cities.get(city).ok_or("unknown city")?;
    crate::air::validate_project_requirements(game, city_state.owner, kind)?;
    let actor = city_state.owner;
    if !crate::congress::competition_project_allowed(game, actor, kind) {
        return Err("project requires an active competition membership".into());
    }
    if !power_project_available(kind) {
        if kind == "recommission_nuclear_reactor" {
            return Err("Recommission Nuclear Reactor requires an installed Nuclear Power Plant in a completed, operational Industrial Zone with no fallout on its tile".into());
        }
        return Err("project requires an operating power plant".into());
    }
    if kind == "create_product" && !crate::culture::product_project_available(game, city) {
        return Err("Create New Product requires Monopolies and Corporations, an operating Corporation, and an available product".into());
    }
    Ok(())
}
#[derive(Clone, Copy)]
enum QuoteCurrencies {
    Both,
    Only {
        currency: Currency,
        prequoted: Option<i32>,
    },
    Neither,
}
impl QuoteCurrencies {
    fn includes(self, currency: Currency) -> bool {
        match self {
            Self::Both => true,
            Self::Only {
                currency: requested,
                ..
            } => requested == currency,
            Self::Neither => false,
        }
    }
}

fn city_facts<'a>(
    quotes: &super::PurchaseQuotes<'_>,
    city: CityId,
    items: impl IntoIterator<Item = &'a Production>,
) -> Option<CityConstructionFacts> {
    quotes.game.cities.get(city)?;
    let city_quotes = quotes.for_city(city);
    Some(city_order_facts(
        quotes,
        city,
        city_quotes.as_ref(),
        items,
        None,
        QuoteCurrencies::Both,
        OrderChecks {
            formation_gates: &FormationCityGates::default(),
            air_training: || crate::air::check_training(quotes.rules, quotes.game, city),
            has_lowlands: || crate::environment::coastal_lowland_count(quotes.game, city) > 0,
            has_river: |plot| quotes.game.board.get(plot).is_some_and(|p| p.river),
            power_project_available: |key: &str| {
                crate::environment::project_allowed(quotes.game, city, key)
            },
        },
    ))
}

#[derive(Default)]
struct FormationCityGates([[OnceCell<Result<(), &'static str>>; 2]; 2]);

impl FormationCityGates {
    fn check(
        &self,
        rules: &Ruleset,
        game: &Game,
        city: CityId,
        domain: Domain,
        formation: UnitFormation,
    ) -> Result<(), &'static str> {
        let naval = usize::from(domain == Domain::Sea);
        let rank = usize::from(formation == UnitFormation::ArmyOrArmada);
        *self.0[naval][rank].get_or_init(|| {
            crate::formation_production::city_gate(rules, game, city, domain, formation)
        })
    }
}

struct OrderChecks<'a, A, L, R, P> {
    formation_gates: &'a FormationCityGates,
    air_training: A,
    has_lowlands: L,
    has_river: R,
    power_project_available: P,
}

fn city_order_facts<'a>(
    quotes: &super::PurchaseQuotes<'_>,
    city: CityId,
    city_quotes: Option<&super::CityPurchaseQuotes<'_, '_>>,
    items: impl IntoIterator<Item = &'a Production>,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
    currencies: QuoteCurrencies,
    checks: OrderChecks<
        '_,
        impl Fn() -> Result<(), &'static str>,
        impl Fn() -> bool,
        impl Fn(PlotId) -> bool,
        impl Fn(&str) -> bool,
    >,
) -> CityConstructionFacts {
    let (rules, game) = (quotes.rules, quotes.game);
    let gold_requested = currencies.includes(Currency::Gold);
    let faith_requested = currencies.includes(Currency::Faith);
    let mut unit_recruitment = Vec::new();
    let mut building_restrictions = Vec::new();
    let mut project_restrictions = Vec::new();
    let mut prices = Vec::new();
    // The observation catalog groups all formations of each unit kind.
    let mut last_unit = None::<(&UnitKind, Option<&UnitDef>, Result<(), RecruitmentDenial>)>;
    let mut has_units = false;
    let mut needs_seaport = false;
    let mut unit_terms = None;
    let air_training = OnceCell::new();
    let wall_upgrade = OnceCell::new();
    // A supplied quote belongs to the assessed order at the head of the iterator.
    let mut first_quote = match currencies {
        QuoteCurrencies::Only {
            prequoted: Some(cost),
            ..
        } => Some(PurchasePrices {
            gold: gold_requested.then_some(cost),
            faith: faith_requested.then_some(cost),
        }),
        _ => None,
    };
    for item in items {
        let prequoted = first_quote.take();
        match item {
            Production::Unit(k) => {
                has_units = true;
                let (kind, unit, gate) = match last_unit {
                    Some(ref previous) if previous.0 == &k.kind => previous,
                    _ => {
                        unit_terms = None;
                        let unit = rules.units.get_kind(&k.kind);
                        let gate = unit_gate(rules, game, city, k.as_str(), unit, || {
                            *air_training.get_or_init(&checks.air_training)
                        });
                        last_unit.insert((&k.kind, unit, gate))
                    }
                };
                let unit = *unit;
                needs_seaport = needs_seaport
                    || needs_seaport_resource_fact_with_unit(rules, k.formation, || unit);
                let recruitment = gate.clone().and_then(|()| {
                    crate::formation_production::gate_with_city(
                        k.formation,
                        || unit,
                        |domain| {
                            checks
                                .formation_gates
                                .check(rules, game, city, domain, k.formation)
                        },
                    )
                    .map_err(RecruitmentDenial::from_static)
                });
                if recruitment.is_ok() && (gold_requested || faith_requested) {
                    let price = prequoted.unwrap_or_else(|| {
                        let [gold, faith] = unit_terms.get_or_insert_with(|| {
                            city_quotes.as_ref().map_or([None, None], |quotes| {
                                let kind = kind.as_str();
                                [
                                    gold_requested
                                        .then(|| quotes.unit_terms(kind, unit, false))
                                        .flatten(),
                                    faith_requested
                                        .then(|| quotes.unit_terms(kind, unit, true))
                                        .flatten(),
                                ]
                            })
                        });
                        PurchasePrices {
                            gold: gold.as_ref().map(|terms| terms.cost(k, quotes.speed)),
                            faith: faith.as_ref().map(|terms| terms.cost(k, quotes.speed)),
                        }
                    });
                    prices.push((PurchaseItem::Unit(k.clone()), price));
                }
                unit_recruitment.push((k.clone(), recruitment));
            }
            Production::Building(k) => {
                building_restrictions.push((
                    k.clone(),
                    building_gate(
                        rules,
                        game,
                        city,
                        k,
                        &wall_upgrade,
                        &checks.has_lowlands,
                        &checks.has_river,
                    ),
                ));
                if gold_requested || faith_requested {
                    let price = prequoted.unwrap_or_else(|| {
                        let definition = building_definition(rules, catalog, k);
                        let cost =
                            |faith| city_quotes?.building_cost(k.as_str(), definition?, faith);
                        PurchasePrices {
                            gold: gold_requested.then(|| cost(false)).flatten(),
                            faith: faith_requested.then(|| cost(true)).flatten(),
                        }
                    });
                    prices.push((PurchaseItem::Building(k.clone()), price));
                }
            }
            Production::Project(k) => {
                let definition = project_definition(rules, catalog, k);
                project_restrictions.push((
                    k.clone(),
                    project_gate(
                        rules,
                        game,
                        city,
                        k.as_str(),
                        definition,
                        &checks.power_project_available,
                    ),
                ));
            }
            _ => {}
        }
    }
    // The observation catalog is already in key order within each map.
    // Collect the entries at once so the maps can be built in bulk.
    let resources_needed = has_units || matches!(currencies, QuoteCurrencies::Both);
    let resource_terms = city_quotes
        .filter(|_| resources_needed)
        .map(|quotes| quotes.resource_terms(needs_seaport));
    CityConstructionFacts {
        resource_retained_percent: resources_needed.then(|| {
            resource_terms.map_or_else(
                || unit_economy::adapter::acquisition_retained_percent(game, city),
                |terms| terms.retained_percent,
            )
        }),
        has_military_academy: resource_terms.is_some_and(|terms| terms.has_military_academy),
        has_seaport: resource_terms.is_some_and(|terms| terms.has_seaport),
        has_ikanda: resource_terms.is_some_and(|terms| terms.has_ikanda),
        extra_specialty_districts: if matches!(currencies, QuoteCurrencies::Both) {
            extra_specialty_districts(game, city)
        } else {
            0
        },
        unit_recruitment: unit_recruitment.into_iter().collect(),
        building_restrictions: building_restrictions.into_iter().collect(),
        project_restrictions: project_restrictions.into_iter().collect(),
        prices: prices.into_iter().collect(),
        ..Default::default()
    }
}

fn extra_specialty_districts(game: &Game, city: CityId) -> u32 {
    crate::culture::city_bonus(game, city, crate::culture::CityBonusKind::ExtraDistricts).max(0)
        as u32
}
mod recruitment_entries {
    use super::*;
    use serde::{Deserializer, Serializer};
    pub fn serialize<S: Serializer>(
        value: &BTreeMap<UnitOrder, Result<(), RecruitmentDenial>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        value.iter().collect::<Vec<_>>().serialize(serializer)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<UnitOrder, Result<(), RecruitmentDenial>>, D::Error> {
        Ok(
            Vec::<(UnitOrder, Result<(), RecruitmentDenial>)>::deserialize(deserializer)?
                .into_iter()
                .collect(),
        )
    }
}
mod price_entries {
    use super::{PurchaseItem, PurchasePrices};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::BTreeMap;
    pub(super) fn serialize<S: Serializer>(
        prices: &BTreeMap<PurchaseItem, PurchasePrices>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        prices.iter().collect::<Vec<_>>().serialize(serializer)
    }
    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<PurchaseItem, PurchasePrices>, D::Error> {
        Vec::<(PurchaseItem, PurchasePrices)>::deserialize(deserializer)
            .map(|entries| entries.into_iter().collect())
    }
}

fn check_feature_clearing(
    context: &ConstructionContext<'_>,
    technologies: &MembershipLookup<'_, TechnologyId>,
    preserve_feature: bool,
    tile: Option<&Plot>,
    uncertain: &mut Option<String>,
) -> Result<(), String> {
    require(
        check_tile(tile, |tile| {
            !tile.feature.is_some_and(Feature::is_fire_affected)
        }),
        "wait for vegetation to regrow before construction",
        uncertain,
    )?;
    require(
        check_tile(tile, |tile| {
            preserve_feature
                || tile.feature.is_none_or(|feature| {
                    context.catalog.map_or_else(
                        || {
                            crate::feature_removal::definition(feature).is_none_or(|removal| {
                                context
                                    .content
                                    .player
                                    .technologies
                                    .contains(removal.technology)
                            })
                        },
                        |catalog| catalog.feature_removal_researched(feature, technologies),
                    ) && !context
                        .facts
                        .protected_features
                        .iter()
                        .any(|f| f.feature() == feature)
                })
        }),
        "feature removal technology missing or clearing banned by World Congress",
        uncertain,
    )
}

pub(crate) fn observe_wonder_sites(
    game: &Game,
    actor: PlayerId,
) -> BTreeMap<PlotId, crate::model::WonderSite> {
    game.world
        .wonder_sites
        .iter()
        .filter(|(plot, site)| {
            game.cities.get(site.city).is_some_and(|c| c.owner == actor)
                || game
                    .players
                    .get(actor)
                    .is_some_and(|p| p.visible.contains(plot))
        })
        .map(|(plot, site)| (*plot, site.clone()))
        .collect()
}

fn wonder_fact_kind<'a>(game: &Game, mut kind: Cow<'a, WonderKind>) -> Cow<'a, WonderKind> {
    if let Some(names) = &game.systems.wonder_types
        && !kind.is_bound_to(names)
    {
        kind.to_mut().bind(names);
    }
    kind
}

fn completed_wonders(game: &Game) -> BTreeSet<WonderKind> {
    let legacy_grants = &game.systems.ordinary_content.completed_wonder_grants;
    game.world
        .wonders
        .keys()
        .map(Cow::Borrowed)
        .chain(legacy_grants.iter().map(|key| Cow::Owned(key.into())))
        .map(|kind| wonder_fact_kind(game, kind).into_owned())
        .collect()
}

fn own_wonders_in_progress(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> BTreeMap<WonderKind, BTreeSet<CityId>> {
    let placed = game.world.wonder_sites.values().filter_map(move |site| {
        (site.status == ConstructionStatus::Placed
            && game.cities.get(site.city).is_some_and(|c| c.owner == actor))
        .then_some((&site.kind, site.city))
    });
    let active = (rules.id == crate::content::STOCK_RULESET_ID)
        .then(|| game.players.get(actor))
        .flatten()
        .into_iter()
        .flat_map(|player| player.cities.iter().copied())
        .filter_map(move |city| {
            let Production::Wonder { kind, .. } = game.cities.get(city)?.production.as_ref()?
            else {
                return None;
            };
            Some((kind, city))
        });
    let mut commitments = BTreeMap::<_, BTreeSet<_>>::new();
    for (kind, city) in active.chain(placed) {
        let kind = wonder_fact_kind(game, Cow::Borrowed(kind)).into_owned();
        commitments.entry(kind).or_default().insert(city);
    }
    commitments
}

fn wonder_commitment_city(cities: &BTreeSet<CityId>, requested: CityId) -> Option<CityId> {
    cities
        .iter()
        .copied()
        .find(|&city| city != requested)
        .or_else(|| cities.first().copied())
}

fn placement_facts(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
) -> ConstructionFacts {
    ConstructionFacts {
        start_era: game.world.start_era,
        wonder_sites: observe_wonder_sites(game, actor),
        own_wonders_in_progress: own_wonders_in_progress(rules, game, actor)
            .into_iter()
            .filter_map(|(kind, cities)| {
                wonder_commitment_city(&cities, city).map(|witness| (kind, witness))
            })
            .collect(),
        revealed_resources: game
            .systems
            .culture
            .people_effects
            .revealed_resources
            .get(&actor)
            .cloned()
            .unwrap_or_default(),
        completed_wonders: completed_wonders(game),
        completed_wonders_known: true,
        protected_features: crate::congress::ClearableFeature::ALL
            .into_iter()
            .filter(|feature| !crate::congress::feature_clear_allowed(game, feature.feature()))
            .collect(),
        original_capital_continent: crate::geography::original_capital_continent(game, actor),
        ..Default::default()
    }
}

fn eligible_unit_definitions<'a, 'b>(
    content: &'b ContentAccess<'a>,
    catalog: Option<&'b ConstructionCatalog<'_, 'a>>,
) -> impl Iterator<Item = (UnitKind, &'a UnitDef)> + 'b
where
    'a: 'b,
{
    let owner = content.player;
    let authored = catalog.is_none().then(|| {
        content.rules.units.iter().filter_map(move |(key, def)| {
            unit_economy::can_recruit_definition(
                || unit_economy::unlocked(owner, def),
                || unit_economy::hard_obsolete(owner, def),
                || {
                    def.requirements
                        .resource
                        .as_deref()
                        .is_none_or(|key| super::has_resource(owner, key))
                },
                || content.available(ContentKind::Unit, key),
            )
            .then(|| (UnitKind::from(key.as_str()), def))
        })
    });
    authored.into_iter().flatten().chain(
        catalog
            .into_iter()
            .flat_map(|catalog| catalog.eligible_units(owner)),
    )
}

/// Apply owner-wide prerequisites before expanding nonspatial actions by city.
fn non_spatial_candidates<'a, 'b>(
    rules: &'a Ruleset,
    content: &'b ContentAccess<'a>,
    catalog: Option<&'b ConstructionCatalog<'_, 'a>>,
    category: Option<player::ConstructionCategory>,
) -> impl Iterator<Item = Production> + 'b
where
    'a: 'b,
{
    let owner = content.player;
    let prerequisites_met = move |requirements| super::requirements_met(owner, requirements);
    let units = category.is_none_or(|kind| kind == player::ConstructionCategory::Units);
    let buildings = category.is_none_or(|kind| kind == player::ConstructionCategory::Buildings);
    let projects = category.is_none_or(|kind| kind == player::ConstructionCategory::Projects);
    let authored_buildings = (catalog.is_none() && buildings).then(|| {
        rules.buildings.iter().filter_map(move |(key, def)| {
            prerequisites_met(&def.requirements).then_some(key.as_str())
        })
    });
    let authored_projects = (catalog.is_none() && projects).then(|| {
        rules.projects.iter().filter_map(move |(key, def)| {
            prerequisites_met(&def.requirements).then_some(key.as_str())
        })
    });
    units
        .then(|| eligible_unit_definitions(content, catalog))
        .into_iter()
        .flatten()
        .flat_map(|(kind, _)| crate::formation_production::orders(kind))
        .map(Production::Unit)
        .chain(
            authored_buildings
                .into_iter()
                .flatten()
                .map(|key| Production::Building(key.into())),
        )
        .chain(
            catalog
                .into_iter()
                .filter(move |_| buildings)
                .flat_map(|catalog| catalog.eligible_buildings(owner))
                .map(Production::Building),
        )
        .chain(
            authored_projects
                .into_iter()
                .flatten()
                .map(|key| Production::Project(key.into())),
        )
        .chain(
            catalog
                .into_iter()
                .filter(move |_| projects)
                .flat_map(|catalog| catalog.eligible_projects(owner))
                .map(|(kind, _)| Production::Project(kind)),
        )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Check {
    Yes,
    No,
    Unknown,
}
impl Check {
    fn from(value: bool) -> Self {
        if value { Self::Yes } else { Self::No }
    }
    fn and(self, other: Self) -> Self {
        if self == Self::No || other == Self::No {
            Self::No
        } else if self == Self::Unknown || other == Self::Unknown {
            Self::Unknown
        } else {
            Self::Yes
        }
    }
    fn or(self, other: Self) -> Self {
        if self == Self::Yes || other == Self::Yes {
            Self::Yes
        } else if self == Self::Unknown || other == Self::Unknown {
            Self::Unknown
        } else {
            Self::No
        }
    }
    fn not(self) -> Self {
        match self {
            Self::Yes => Self::No,
            Self::No => Self::Yes,
            Self::Unknown => Self::Unknown,
        }
    }
}
fn require(check: Check, message: &str, uncertain: &mut Option<String>) -> Result<(), String> {
    require_with(check, || message.into(), uncertain)
}

fn require_with(
    check: Check,
    message: impl FnOnce() -> String,
    uncertain: &mut Option<String>,
) -> Result<(), String> {
    match check {
        Check::Yes => Ok(()),
        Check::No => Err(message()),
        Check::Unknown => {
            uncertain.get_or_insert_with(message);
            Ok(())
        }
    }
}

fn check_tile(tile: Option<&Plot>, predicate: impl FnOnce(&Plot) -> bool) -> Check {
    tile.map_or(Check::Unknown, |p| Check::from(predicate(p)))
}

fn gate(
    gate: Option<&Result<(), impl ToString>>,
    uncertain: &mut Option<String>,
) -> Result<(), String> {
    match gate {
        Some(result) => result.as_ref().map_err(ToString::to_string).copied(),
        None => {
            uncertain.get_or_insert("own construction context unavailable".into());
            Ok(())
        }
    }
}
#[derive(Clone, Copy)]
enum Tiles<'a> {
    Truth(&'a Board),
    Known {
        plots: &'a BTreeMap<PlotId, Plot>,
        visible: &'a BTreeSet<PlotId>,
        discovered: &'a BTreeSet<PlotId>,
    },
}
#[derive(Clone, Copy)]
struct DistrictFacts<'a> {
    layout: &'a DistrictLayout,
    construction: ConstructionStatus,
    construction_cost: Option<i32>,
    city: CityId,
    kind: DistrictKind,
    pillaged: bool,
    buildings: Option<&'a BuildingInventory>,
    plot: PlotId,
}
impl<'a> DistrictFacts<'a> {
    fn from_district(d: &'a District, owned: bool) -> Self {
        Self {
            layout: &d.layout,
            construction: d.construction,
            construction_cost: owned.then_some(d.construction_cost),
            city: d.city,
            kind: d.kind,
            pillaged: d.pillaged,
            buildings: owned.then_some(&d.buildings),
            plot: d.plot,
        }
    }
}
struct PlacementMap<'a> {
    geometry: HexGeometry,
    tiles: Tiles<'a>,
    resources: Option<&'a CompiledResources<'a>>,
    districts: BTreeMap<DistrictId, DistrictFacts<'a>>,
    natural_wonders: BTreeSet<PlotId>,
    continents: &'a BTreeMap<PlotId, ContinentId>,
    known_fallout: BTreeSet<PlotId>,
    game: &'a Game,
}
impl<'a> PlacementMap<'a> {
    fn resource_construction<'r>(
        &'r self,
        rules: &'r Ruleset,
        kind: &ResourceKind,
    ) -> Option<ResourceConstruction<'r>> {
        match self.resources {
            Some(resources) => resources.construction(kind),
            None => rules
                .resources
                .get(kind.as_str())
                .map(ResourceConstruction::by_name),
        }
    }

    fn tile(&self, id: PlotId) -> Option<&Plot> {
        match self.tiles {
            Tiles::Truth(board) => board.get(id),
            Tiles::Known { plots, visible, .. } => {
                visible.contains(&id).then(|| plots.get(&id)).flatten()
            }
        }
    }
    fn bridge_axes(&self, kind: &str, plot: PlotId) -> crate::bridges::PlacementAxes {
        if kind == "golden_gate_bridge" {
            use crate::bridges::GoldenGateNeighbor;
            return crate::bridges::golden_gate_axes(self.geometry, plot, |id| {
                let tile = self.tile(id)?;
                Some(if tile.terrain == TileTerrain::Coast {
                    GoldenGateNeighbor::Shallow
                } else if super::is_passable_land(tile) && crate::geography::passable(self.game, id)
                {
                    GoldenGateNeighbor::Bank
                } else {
                    GoldenGateNeighbor::Other
                })
            });
        }
        match crate::bridges::axes(self.geometry, plot, |id| self.tile(id).cloned()) {
            Some(axes) => crate::bridges::PlacementAxes {
                certain: axes.clone(),
                possible: axes,
            },
            None => crate::bridges::PlacementAxes {
                certain: Vec::new(),
                possible: vec![0, 1, 2],
            },
        }
    }
    fn coastal_flooded(&self, id: PlotId) -> Option<bool> {
        self.tile(id)?;
        Some(flood_at(self.game, id))
    }
    fn contaminated(&self, plot: PlotId) -> bool {
        match self.tiles {
            Tiles::Truth(_) => crate::air::fallout_at(self.game, plot),
            Tiles::Known { .. } => self.known_fallout.contains(&plot),
        }
    }
    fn continent(&self, id: PlotId) -> Option<&ContinentId> {
        if let Tiles::Known { discovered, .. } = self.tiles
            && !discovered.contains(&id)
        {
            return None;
        }
        self.continents.get(&id)
    }
    fn check(&self, id: PlotId, predicate: impl FnOnce(&Plot) -> bool) -> Check {
        check_tile(self.tile(id), predicate)
    }
    fn river_edge(&self, a: PlotId, b: PlotId) -> Check {
        // The observation charts an edge only after both of its banks are known.
        if let Tiles::Known { plots, .. } = self.tiles
            && (!plots.contains_key(&a) || !plots.contains_key(&b))
        {
            return Check::Unknown;
        }
        Check::from(self.game.board.is_river_crossing(a, b))
    }
    fn dam(
        &self,
        rules: &Ruleset,
        owner: PlayerId,
        plot: PlotId,
        placed: bool,
        uncertain: &mut Option<String>,
    ) -> Result<bool, String> {
        if !placed {
            require(
                self.check(plot, floodplain),
                "Dam requires Floodplains",
                uncertain,
            )?;
        }
        let board = &self.game.board;
        let blocks_dam = |bank, tile: &Plot| {
            tile.district
                .and_then(|id| self.game.districts.get(id))
                .is_some_and(|d| {
                    d.plot == bank
                        && d.kind == DistrictKind::Dam
                        && (crate::production::district_operational(d)
                            || (!placed
                                && self
                                    .game
                                    .cities
                                    .get(d.city)
                                    .is_some_and(|c| c.owner == owner)))
                })
        };
        if rules.id == crate::content::STOCK_RULESET_ID
            && rules.river_names.is_none()
            && board
                .river_registrations()
                .iter()
                .any(|record| matches!(record, RiverRegistration::Directed { .. }))
        {
            let truth = matches!(self.tiles, Tiles::Truth(_));
            if !truth && self.tile(plot).is_none_or(|tile| tile.owner != Some(owner)) {
                return Ok(true);
            }
            // Stock build targets use the complete river data for owned sites.
            // Disclose only the resulting eligibility to the player.
            return self
                .directed_dam_placement(plot, |bank| {
                    bank != plot && board.get(bank).is_some_and(|tile| blocks_dam(bank, tile))
                })
                .map(|()| false)
                .map_err(|reason| if truth { reason } else { DAM_SITE_UNAVAILABLE }.into());
        }

        let (charted, fully_charted, fully_visible) = match self.tiles {
            Tiles::Truth(_) => (None, true, true),
            Tiles::Known { plots, visible, .. } => (
                Some(plots),
                plots.len() == board.plots.len(),
                visible.len() == board.plots.len(),
            ),
        };
        let known = |p| charted.is_none_or(|plots| plots.contains_key(&p));
        let own_sites = OnceCell::new();
        let blocks = |bank| {
            bank != plot
                && match self.tile(bank) {
                    Some(tile) => blocks_dam(bank, tile),
                    None => own_sites
                        .get_or_init(|| self.owned_blocking_dam_sites(owner, placed))
                        .contains(&bank),
                }
        };

        let mut sides = BTreeMap::new();
        let mut unknown_sides = 0;
        for other in self.geometry.neighbors(plot) {
            if !known(plot) || !known(other) {
                unknown_sides += 1;
            } else if let Some(river) = board.river_id(plot, other) {
                *sides.entry(river).or_insert(0) += 1;
            }
        }
        let explicit = if fully_charted {
            board
                .first_floodplain_river(plot)
                .and_then(|id| Some((id, board.river_floodplains(id)?)))
        } else {
            // A charted edge discloses its identity and its river's membership
            // at this site. A hidden earlier member may still take precedence.
            board
                .rivers()
                .find(|(id, members)| sides.contains_key(id) && members.contains(&plot))
        };
        if let Some((river, members)) = explicit {
            let sides = sides.get(&river).copied().unwrap_or_default();
            if sides < 2 {
                if sides + unknown_sides < 2 {
                    return Err(DAM_WITHOUT_TWO_RIVER_SIDES.into());
                }
                uncertain.get_or_insert("Dam river sides unconfirmed".into());
            }
            // An earlier uncharted member can only rescue a blocked placement
            // if at least two of its edges at this site are uncharted.
            if unknown_sides < 2 && members.iter().copied().filter(|&p| known(p)).any(blocks) {
                return Err(DAM_BLOCKED_ON_RIVER.into());
            }
            return Ok(!fully_charted || !fully_visible);
        }

        let mut edges = BTreeSet::new();
        let network = if charted.is_some() {
            self.chart_legacy_river_from(plot, &mut edges);
            let blocking_banks: BTreeSet<_> = edges
                .iter()
                .flat_map(|&(a, b)| [a, b])
                .filter(|&bank| blocks(bank))
                .collect();
            for bank in blocking_banks {
                self.chart_legacy_river_from(bank, &mut edges);
            }
            RiverNetwork::new(self.geometry, &edges)
        } else {
            RiverNetwork::for_board(board)
        };
        let river = network.river_at(plot);
        let incomplete_topology = |site| {
            !fully_charted
                && (!known(site)
                    || self.geometry.neighbors(site).into_iter().any(|p| !known(p))
                    || network.rivers_at(site).any(|id| {
                        network.river(id).edges.iter().any(|&edge| {
                            edges_sharing_river_vertex(self.geometry, edge)
                                .any(|(a, b)| !known(a) || !known(b))
                        })
                    }))
        };
        let incomplete = incomplete_topology(plot);
        if !placed && river.is_none_or(|(_, sides)| sides < 2) {
            let charted_sides = self
                .geometry
                .neighbors(plot)
                .into_iter()
                .filter(|&p| edges.contains(&(plot.min(p), plot.max(p))))
                .count();
            if !incomplete || charted_sides + unknown_sides < 2 {
                return Err(DAM_WITHOUT_TWO_RIVER_SIDES.into());
            }
            uncertain.get_or_insert("Dam river sides unconfirmed".into());
        }
        if let Some((river, _)) = river {
            let banks = &network.river(river).banks;
            if !incomplete
                && banks.iter().copied().any(|bank| {
                    blocks(bank)
                        && !incomplete_topology(bank)
                        && network.river_at(bank).is_some_and(|(id, _)| id == river)
                })
            {
                return Err(DAM_BLOCKED_ON_RIVER.into());
            }
            // Uncharted memberships may override the inferred river, even when
            // this component's local geometry is fully charted.
            return Ok(!fully_charted || banks.iter().any(|&bank| self.tile(bank).is_none()));
        }
        Ok(incomplete)
    }

    fn directed_dam_placement(
        &self,
        plot: PlotId,
        blocks: impl FnMut(PlotId) -> bool,
    ) -> Result<(), &'static str> {
        let board = &self.game.board;
        let (river, members) = board
            .rivers()
            .find(|(_, members)| members.contains(&plot))
            .ok_or(DAM_WITHOUT_RIVER)?;
        if !self
            .game
            .systems
            .geography
            .river_names
            .get(&river)
            .is_some_and(|name| name.stock_name_ordinal.is_some())
        {
            return Err(DAM_WITHOUT_RIVER_NAME);
        }
        if board
            .river_registrations()
            .iter()
            .copied()
            .filter(|&record| record.river() == river && record.banks(board).contains(&Some(plot)))
            .nth(1)
            .is_none()
        {
            return Err(DAM_WITHOUT_TWO_RIVER_SIDES);
        }
        if members.iter().copied().any(blocks) {
            return Err(DAM_BLOCKED_ON_RIVER);
        }
        Ok(())
    }

    fn owned_blocking_dam_sites(&self, owner: PlayerId, placed: bool) -> BTreeSet<PlotId> {
        self.game
            .players
            .get(owner)
            .into_iter()
            .flat_map(|player| player.cities.iter().copied())
            .filter_map(|id| self.game.cities.get(id).filter(|city| city.owner == owner))
            .flat_map(|city| city.districts.iter().copied())
            .filter_map(|id| {
                let district = self.game.districts.get(id)?;
                (district.kind == DistrictKind::Dam
                    && (!placed || crate::production::district_operational(district)))
                .then_some(district.plot)
            })
            .collect()
    }

    fn chart_legacy_river_from(&self, plot: PlotId, edges: &mut BTreeSet<RiverEdge>) {
        let board = &self.game.board;
        let charted = |&(a, b): &RiverEdge| {
            self.river_edge(a, b) == Check::Yes && board.river_id(a, b).is_none()
        };
        let mut queue: Vec<_> = self
            .geometry
            .neighbors(plot)
            .into_iter()
            .map(|other| (plot.min(other), plot.max(other)))
            .filter(charted)
            .filter(|edge| edges.insert(*edge))
            .collect();
        while let Some(edge) = queue.pop() {
            queue.extend(
                edges_sharing_river_vertex(self.geometry, edge)
                    .filter(charted)
                    .filter(|edge| edges.insert(*edge)),
            );
        }
    }

    fn any(
        &self,
        ids: impl IntoIterator<Item = PlotId>,
        mut predicate: impl FnMut(PlotId) -> Check,
    ) -> Check {
        ids.into_iter()
            .fold(Check::No, |result, id| result.or(predicate(id)))
    }
    fn charted_water(&self, plot: PlotId) -> Option<bool> {
        match self.tiles {
            Tiles::Truth(board) => Some(board.get(plot).is_some_and(super::is_water)),
            Tiles::Known { plots, .. } => plots.get(&plot).map(super::is_water),
        }
    }
    fn lake(&self, plot: PlotId) -> Check {
        crate::geography::lake_from_water_knowledge(self.geometry, plot, |id| {
            self.charted_water(id)
        })
        .map_or(Check::Unknown, Check::from)
    }
    fn discloses_stock_water_placement(&self, rules: &Ruleset, site: PlotId) -> bool {
        // The stock chooser reports the water condition for a charted build site.
        rules.id == crate::content::STOCK_RULESET_ID && self.charted_water(site).is_some()
    }
    fn district(
        &self,
        rules: &Ruleset,
        city: CityId,
        plot: PlotId,
        kind: &str,
        building: bool,
    ) -> Check {
        let Some(tile) = self.tile(plot) else {
            return Check::Unknown;
        };
        let Some(id) = tile.district else {
            return Check::No;
        };
        let Some(d) = self.districts.get(&id) else {
            return Check::Unknown;
        };
        if d.city != city || d.construction != ConstructionStatus::Complete || d.pillaged {
            return Check::No;
        }
        if building {
            d.buildings.map_or(Check::Unknown, |keys| {
                Check::from(
                    keys.unpillaged()
                        .any(|k| civilization::is_kind(rules, ContentKind::Building, k, kind)),
                )
            })
        } else {
            Check::from(civilization::is_kind(
                rules,
                ContentKind::District,
                d.kind.as_str(),
                kind,
            ))
        }
    }
}
fn truth_map(game: &Game) -> PlacementMap<'_> {
    PlacementMap {
        geometry: game.board.geometry(),
        tiles: Tiles::Truth(&game.board),
        resources: None,
        districts: game
            .districts
            .iter()
            .map(|(id, d)| (id, DistrictFacts::from_district(d, true)))
            .collect(),
        natural_wonders: game
            .systems
            .geography
            .wonders
            .values()
            .flat_map(|w| w.tiles.iter().copied())
            .collect(),
        continents: &game.systems.geography.continents,
        known_fallout: BTreeSet::new(),
        game,
    }
}

fn spatial_site(item: &Production) -> Option<PlotId> {
    match item {
        Production::District { plot, .. } | Production::Wonder { plot, .. } => Some(*plot),
        _ => None,
    }
}

/// Confirm a player-issued placement using the same disclosed facts as discovery.
/// Most orders need only this city's districts and the site's visible neighbors.
pub(crate) fn confirm_spatial_acquisition(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
    currency: Option<Currency>,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> Result<(), String> {
    let Some(site) = spatial_site(item) else {
        return Ok(());
    };
    let c = game.cities.get(city).ok_or("unknown city")?;
    let player = game.players.get(c.owner).ok_or("unknown owner")?;
    let geometry = game.board.geometry();
    let tiles = Tiles::Known {
        plots: &player.known_plots,
        visible: &player.visible,
        discovered: &player.discovered,
    };
    let mut districts: BTreeMap<_, _> = c
        .districts
        .iter()
        .filter_map(|id| {
            game.districts
                .get(*id)
                .map(|d| (*id, DistrictFacts::from_district(d, true)))
        })
        .collect();
    for plot in geometry.neighbors(site) {
        if player.visible.contains(&plot)
            && let Some(id) = player.known_plots.get(&plot).and_then(|p| p.district)
            && let Some(d) = game.districts.get(id)
        {
            districts
                .entry(id)
                .or_insert_with(|| DistrictFacts::from_district(d, false));
        }
    }
    if matches!(item, Production::District { kind, .. }
        if crate::ordinary_content::diplomatic_quarter_district(rules, *kind))
    {
        for id in player
            .cities
            .iter()
            .filter(|&&other| other != city)
            .filter_map(|&other| game.cities.get(other))
            .flat_map(|other| other.districts.iter().copied())
        {
            if let Some(d) = game.districts.get(id)
                && crate::ordinary_content::diplomatic_quarter_district(rules, d.kind)
            {
                districts.insert(id, DistrictFacts::from_district(d, true));
            }
        }
    }
    let mut natural_wonders = BTreeSet::new();
    let geography = &game.systems.geography;
    if crate::geography::known_natural_wonder_at(game, c.owner, site).is_some() {
        natural_wonders.insert(site);
    }
    let map = PlacementMap {
        geometry,
        tiles,
        resources: catalog.map(ConstructionCatalog::resources),
        districts,
        natural_wonders,
        continents: &geography.continents,
        known_fallout: std::iter::once(site)
            .filter(|&plot| player.visible.contains(&plot) && crate::air::fallout_at(game, plot))
            .collect(),
        game,
    };
    let mut facts = placement_facts(rules, game, c.owner, city);
    if matches!(item, Production::District { .. }) {
        facts.district_pricing = crate::district_pricing::context(rules, game, c.owner);
    }
    if crate::culture::protected_plot(game, site) {
        facts.protected_plots.insert(site);
    }
    let city_facts = CityConstructionFacts {
        extra_specialty_districts: extra_specialty_districts(game, city),
        district_purchase: currency.and_then(|_| district_purchase_terms(rules, game, city)),
        ..Default::default()
    };
    let context = ConstructionContext {
        catalog,
        content: &ContentAccess::new(rules, player),
        city_id: city,
        city: c,
        city_facts: &city_facts,
        facts: &facts,
        map: &map,
        expedition_destination: expedition_destination(game),
        speed_percent: crate::environment::speed_percent(game),
        fundable_successors: None,
    };
    let method = currency.map_or(AcquisitionMethod::Selection, |currency| {
        AcquisitionMethod::Purchase {
            faith: currency == Currency::Faith,
        }
    });
    let assessment = eligibility(&context, item, method)?;
    match assessment.uncertain {
        Some(reason) => Err(format!("construction placement unconfirmed: {reason}")),
        None => Ok(()),
    }
}

#[derive(Clone, Copy)]
struct ConstructionContext<'a> {
    catalog: Option<&'a ConstructionCatalog<'a, 'a>>,
    content: &'a ContentAccess<'a>,
    city_id: CityId,
    city: &'a City,
    city_facts: &'a CityConstructionFacts,
    facts: &'a ConstructionFacts,
    map: &'a PlacementMap<'a>,
    expedition_destination: ExpeditionDestination,
    speed_percent: u32,
    /// Admission only projects facts for the requested order and these candidates.
    fundable_successors: Option<&'a [UnitOrder]>,
}

impl ConstructionContext<'_> {
    fn technology_completions(&self) -> MembershipLookup<'_, TechnologyId> {
        let player = self.content.player;
        self.catalog.map_or_else(
            || MembershipLookup::ByName(&player.technologies),
            |catalog| catalog.technology_completions(player),
        )
    }
}

fn district_unlock(
    content: &ContentAccess<'_>,
    kind: DistrictKind,
    requirements: &AcquisitionPrerequisites<'_, '_>,
    availability: Option<DistrictAvailability>,
) -> Result<(), &'static str> {
    if !availability.map_or_else(
        || content.available(ContentKind::District, kind.as_str()),
        |facts| facts.available,
    ) {
        return Err("district unavailable to this civilization");
    }
    let (rules, player) = (content.rules, content.player);
    requirements
        .district_met(player, || {
            let canal_family = availability.map_or_else(
                || {
                    civilization::is_kind(
                        rules,
                        ContentKind::District,
                        kind.as_str(),
                        DistrictKind::Canal.as_str(),
                    )
                },
                |facts| facts.canal_family,
            );
            canal_family
                && civilization::traits::has(
                    rules,
                    player,
                    civilization::traits::Trait::MandateHeaven,
                )
        })
        .then_some(())
        .ok_or("district prerequisites unmet")
}

fn ordinary_district_site(
    rules: &Ruleset,
    map: &PlacementMap<'_>,
    plot: PlotId,
    center: PlotId,
    family: DistrictKind,
    uncertain: &mut Option<String>,
    lake_boundary_unconfirmed: &mut bool,
) -> Result<(), String> {
    match family {
        DistrictKind::Aqueduct => {
            if map.geometry.distance(plot, center) != Some(1) {
                return Err("Aqueduct requires an adjacent City Center".into());
            }
            let mut sources = map
                .geometry
                .neighbors(plot)
                .into_iter()
                .filter(|&p| p != center);
            let missing_source = "Aqueduct requires an adjacent Mountain, Oasis, Lake, or river edge away from the City Center";
            let spring = |tile: &Plot| {
                tile.terrain == TileTerrain::Mountain || tile.feature == Some(Feature::Oasis)
            };
            if map.discloses_stock_water_placement(rules, plot) {
                let board = &map.game.board;
                return require(
                    Check::from(sources.any(|source| {
                        board.is_river_crossing(plot, source)
                            || board.get(source).is_some_and(spring)
                            || crate::geography::is_lake(map.game, source)
                    })),
                    missing_source,
                    uncertain,
                );
            }
            let mut possible_lake = false;
            let check = map.any(sources, |p| {
                let river = map.river_edge(plot, p);
                let alternate = river.or(map.check(p, spring));
                if alternate == Check::Yes {
                    return Check::Yes;
                }
                let lake = map.lake(p);
                possible_lake |= lake == Check::Unknown && map.charted_water(p) == Some(true);
                alternate.or(lake)
            });
            if check == Check::Unknown && possible_lake {
                *lake_boundary_unconfirmed = true;
                return Ok(());
            }
            require(check, missing_source, uncertain)
        }
        DistrictKind::Encampment | DistrictKind::Preserve => {
            let adjacent_center =
                Check::from(map.geometry.distance(plot, center) == Some(1))
                    .or(map.any(map.geometry.neighbors(plot), |p| {
                        map.check(p, |tile| tile.city.is_some())
                    }));
            let message = if family == DistrictKind::Encampment {
                "Encampment cannot adjoin a City Center"
            } else {
                "Preserve cannot adjoin a City Center"
            };
            require(adjacent_center.not(), message, uncertain)
        }
        DistrictKind::Aerodrome => require(
            map.check(plot, |p| !p.hills),
            "Aerodrome requires flat land",
            uncertain,
        ),
        DistrictKind::Harbor | DistrictKind::WaterPark => {
            let message = if family == DistrictKind::Harbor {
                "Harbor requires Coast or Lake next to land and cannot be built on Reef"
            } else {
                "Water Park requires Coast or Lake next to land and cannot be built on Reef"
            };
            require(
                map.check(plot, |p| {
                    // Lakes also use Coast terrain in the board model.
                    p.terrain == TileTerrain::Coast && p.feature != Some(Feature::Reef)
                })
                .and(map.any(map.geometry.neighbors(plot), |p| {
                    map.check(p, |tile| !super::is_water(tile))
                })),
                message,
                uncertain,
            )
        }
        _ => Ok(()),
    }
}

fn district_placement<'a>(
    context: &ConstructionContext<'a>,
    plot: PlotId,
    kind: &DistrictKind,
    uncertain: &mut Option<String>,
    lake_boundary_unconfirmed: &mut bool,
    virtual_water: Option<PlotId>,
    bonus: bool,
) -> Result<(Option<DistrictId>, &'a DistrictDef), String> {
    let ConstructionContext {
        catalog,
        content,
        city_id: city,
        city: c,
        city_facts,
        facts,
        map,
        ..
    } = *context;
    let (rules, player) = (content.rules, content.player);
    let (def, requirements) = match catalog {
        Some(catalog) => catalog.district_entry(kind),
        None => rules
            .districts
            .get(*kind)
            .map(|def| (def, AcquisitionPrerequisites::Named(&def.requirements))),
    }
    .ok_or("unknown district")?;
    let availability =
        catalog.and_then(|catalog| catalog.infrastructure().district_availability(player, kind));
    district_unlock(content, *kind, &requirements, availability)?;
    let distance = map.geometry.distance(c.plot, plot);
    if *kind == DistrictKind::CityCenter
        || !c.territory.contains(&plot)
        || distance.is_none_or(|d| d > 3)
    {
        return Err("invalid district plot".into());
    }
    if facts.protected_plots.contains(&plot) {
        return Err("national park plot protected".into());
    }
    let existing = || map.districts.iter().filter(|(_, d)| d.city == city);
    let placed = existing()
        .find(|(_, d)| {
            d.plot == plot && d.kind == *kind && d.construction == ConstructionStatus::Placed
        })
        .map(|(&id, _)| id);
    if let Some(id) = placed {
        if map.contaminated(plot) {
            return Err("district construction is contaminated by fallout".into());
        }
        require(
            map.check(plot, |p| p.owner == Some(c.owner)),
            "district construction plot no longer owned",
            uncertain,
        )?;
        if !bonus && c.production_bank.investments.iter().any(|entry| {
            matches!(&entry.item, Production::Wonder{layout: WonderLayout::Canal(plan),..} if plan.districts.iter().any(|d| d.plot==plot))
        }) { return Err("Canal site belongs to a wonder commitment".into()); }
        return Ok((Some(id), def));
    }
    let family =
        civilization::infrastructure::root(rules, ContentKind::District, kind.as_str()).ok();
    let has_family = |family| {
        existing().any(|(_, d)| {
            civilization::infrastructure::root(rules, ContentKind::District, d.kind.as_str()).ok()
                == Some(family)
        })
    };
    if crate::ordinary_content::government_plaza_district(rules, *kind)
        && map.districts.values().any(|d| {
            player.cities.contains(&d.city)
                && crate::ordinary_content::government_plaza_district(rules, d.kind)
        })
    {
        return Err("Government Plaza already present in empire".into());
    }
    if crate::ordinary_content::diplomatic_quarter_district(rules, *kind)
        && map.districts.values().any(|d| {
            player.cities.contains(&d.city)
                && crate::ordinary_content::diplomatic_quarter_district(rules, d.kind)
        })
    {
        return Err("Diplomatic Quarter already present in empire".into());
    }
    if facts.wonder_sites.contains_key(&plot) {
        return Err("wonder construction site reserves district plot".into());
    }
    if !bonus && !def.naval_passage && *kind != DistrictKind::Dam && family.is_some_and(has_family)
    {
        return Err("district already present".into());
    }
    let exclusion = match family.and_then(DistrictKind::from_key) {
        Some(DistrictKind::EntertainmentComplex) => Some((DistrictKind::WaterPark, "Water Park")),
        Some(DistrictKind::WaterPark) => {
            Some((DistrictKind::EntertainmentComplex, "Entertainment Complex"))
        }
        _ => None,
    };
    if let Some((other_family, other_name)) = exclusion
        && has_family(other_family.as_str())
    {
        return Err(format!("city already has a {other_name}"));
    }
    if def.specialty
        && existing()
            .filter(|(_, d)| {
                district_definition(rules, catalog, &d.kind).is_some_and(|d| d.specialty)
            })
            .count()
            >= crate::city_economy::specialty_district_cap(c.population)
                + civilization::traits::specialty_district_capacity_bonus(rules, player) as usize
                + city_facts.extra_specialty_districts as usize
    {
        return Err("specialty district population limit".into());
    }
    if c.population < def.population_required {
        return Err("district population requirement unmet".into());
    }
    use crate::civilization::traits::{Trait, has};
    if def.specialty && distance == Some(1) && has(rules, player, Trait::Hallstatt) {
        return Err("Gaul specialty districts cannot adjoin a City Center".into());
    }
    civilization::complete::validate_new_district_owner(
        rules,
        *kind,
        has(rules, player, Trait::ReligiousConvert),
    )?;
    let preserve_feature = has(rules, player, Trait::NineDragonRiverDelta);
    let tile = map.tile(plot);
    let technologies = context.technology_completions();
    check_feature_clearing(context, &technologies, preserve_feature, tile, uncertain)?;
    let resource = tile
        .and_then(|tile| tile.resource.as_ref())
        .and_then(|key| map.resource_construction(rules, key));
    require(
        check_tile(tile, |_| {
            resource.is_none_or(|resource| {
                resource.class != ResourceClass::Bonus || resource.can_harvest(&technologies)
            })
        }),
        "resource removal technology missing",
        uncertain,
    )?;
    require(
        check_tile(tile, |p| {
            p.owner == Some(c.owner)
                && p.city.is_none()
                && p.district.is_none()
                && p.wonder.is_none()
                && p.terrain != TileTerrain::Mountain
                && p.feature != Some(Feature::Ice)
                && !map.natural_wonders.contains(&plot)
                && resource.is_none_or(|resource| {
                    resource.class == ResourceClass::Bonus
                        || resource.hidden_by_technology(&technologies)
                })
        }),
        "invalid district plot",
        uncertain,
    )?;
    require(
        check_tile(tile, |p| def.coastal == super::is_water(p)),
        "district land/coast placement mismatch",
        uncertain,
    )?;
    if let Some(family) = family.and_then(DistrictKind::from_key) {
        ordinary_district_site(
            rules,
            map,
            plot,
            c.plot,
            family,
            uncertain,
            lake_boundary_unconfirmed,
        )?;
    }
    if preserve_feature && def.specialty && !def.coastal && *kind != DistrictKind::Thanh {
        require(
            check_tile(tile, |p| {
                matches!(
                    p.feature,
                    Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
                )
            }),
            "Vietnam specialty districts require Woods, Rainforest, or Marsh",
            uncertain,
        )?;
    }
    if civilization::is_kind(
        rules,
        ContentKind::District,
        kind.as_str(),
        crate::space_race::SPACEPORT,
    ) {
        require(
            check_tile(tile, |p| !p.hills),
            "Spaceport requires flat land",
            uncertain,
        )?;
    }
    if def.naval_passage {
        match crate::canals::ordinary_topology(map.geometry, plot, virtual_water, |id| {
            map.tile(id).cloned()
        }) {
            Some(true) => {}
            Some(false) => {
                return Err(
                    "Canal requires flat land, two separated water/city openings and land banks"
                        .into(),
                );
            }
            None => {
                uncertain.get_or_insert("Canal endpoint terrain unavailable".into());
            }
        }
    }
    if matches!(kind, DistrictKind::Seowon | DistrictKind::Acropolis) {
        require(
            check_tile(tile, |p| p.hills),
            "unique district requires hills",
            uncertain,
        )?;
    }
    Ok((None, def))
}

fn assess_district_purchase(
    context: &ConstructionContext<'_>,
    kind: DistrictKind,
    plot: PlotId,
    placed: Option<DistrictId>,
    currency: Currency,
) -> Result<DistrictPurchasePlan, String> {
    let terms = context
        .city_facts
        .district_purchase
        .ok_or("item cannot be purchased with this currency")?;
    let stock = crate::district_pricing::uses_stock_prices(context.content.rules);
    let current_price = || {
        crate::district_pricing::quote(
            context.content.rules,
            context
                .facts
                .district_pricing
                .as_ref()
                .filter(|price| price.actor == context.city.owner)
                .ok_or("district pricing context unavailable")?,
            context.facts.start_era,
            kind,
            true,
        )
        .ok_or("district construction cost unavailable")
    };
    let (site, construction_cost) = if let Some(id) = placed {
        let cost = if stock {
            current_price()?
        } else {
            context.map.districts[&id]
                .construction_cost
                .ok_or("placed district cost unavailable")?
        };
        (DistrictPurchaseSite::Placed(id), cost)
    } else {
        let construction_cost = current_price()?;
        (
            DistrictPurchaseSite::New {
                plot,
                construction_cost,
            },
            construction_cost,
        )
    };
    let currency_cost = if stock {
        terms.stock_cost(construction_cost, currency)
    } else {
        terms.cost(construction_cost, currency, context.facts.start_era)
    }
    .ok_or("item cannot be purchased with this currency")?;
    Ok(DistrictPurchasePlan {
        site,
        currency_cost,
    })
}

fn canal_plans(
    context: &ConstructionContext<'_>,
    plot: PlotId,
) -> (Vec<crate::canals::CanalPlan>, bool) {
    use crate::canals::{CanalDistrictPlan, CanalPlan};
    let map = context.map;
    let Some(h) = map.geometry.hex(plot) else {
        return (vec![], false);
    };
    let content = context.content;
    let district_kind = match context.catalog {
        Some(catalog) => catalog.districts().find_map(|(kind, def, _)| {
            (def.naval_passage
                && catalog
                    .infrastructure()
                    .district_availability(content.player, &kind)
                    .is_some_and(|facts| facts.available))
            .then_some(kind)
        }),
        None => content.rules.districts.iter().find_map(|(key, def)| {
            (def.naval_passage && content.available(ContentKind::District, key.as_str()))
                .then(|| DistrictKind::from(key))
        }),
    };
    let Some(district_kind) = district_kind else {
        return (vec![], false);
    };
    let mut plans = Vec::new();
    let mut unknown = false;
    for axis in 0..3 {
        let (Some(a), Some(b)) = (
            map.geometry.id_at(h.neighbor(axis)),
            map.geometry.id_at(h.neighbor(axis + 3)),
        ) else {
            continue;
        };
        if a == b || a == plot || b == plot {
            continue;
        }
        let mut combinations: Vec<Vec<CanalDistrictPlan>> = vec![vec![]];
        for side in [a, b] {
            let Some(tile) = map.tile(side) else {
                unknown = true;
                combinations.clear();
                break;
            };
            if super::is_water(tile) || tile.city.is_some() {
                continue;
            }
            let mut uncertain = None;
            let mut lake_boundary_unconfirmed = false;
            if district_placement(
                context,
                side,
                &district_kind,
                &mut uncertain,
                &mut lake_boundary_unconfirmed,
                Some(plot),
                true,
            )
            .is_err()
            {
                combinations.clear();
                break;
            }
            if uncertain.is_some() || lake_boundary_unconfirmed {
                unknown = true;
                combinations.clear();
                break;
            }
            let pairs = if let Some(id) = tile.district {
                match map.districts.get(&id).map(|d| d.layout) {
                    Some(DistrictLayout::NavalPassage { ports }) => Some(vec![*ports]),
                    _ => Some(vec![]),
                }
            } else {
                crate::canals::ordinary_port_pairs(map.geometry, side, Some(plot), |id| {
                    map.tile(id).cloned()
                })
            };
            let Some(pairs) = pairs else {
                unknown = true;
                combinations.clear();
                break;
            };
            combinations = combinations
                .into_iter()
                .flat_map(|combination| {
                    pairs
                        .iter()
                        .filter(|ports| ports.contains(&plot))
                        .map(move |ports| {
                            let mut next = combination.clone();
                            next.push(CanalDistrictPlan {
                                plot: side,
                                kind: district_kind,
                                ports: *ports,
                            });
                            next
                        })
                })
                .collect();
        }
        for mut districts in combinations.into_iter().filter(|d| !d.is_empty()) {
            districts.sort_by_key(|d| d.plot);
            plans.push(CanalPlan {
                axis: axis as u8,
                sides: [a, b],
                districts,
            });
        }
    }
    (plans, unknown)
}

fn wonder_placement(
    context: &ConstructionContext<'_>,
    plot: PlotId,
    kind: &WonderKind,
    def: &WonderDef,
    start_era_allowed: bool,
    continuing: bool,
    uncertain: &mut Option<String>,
    lake_boundary_unconfirmed: &mut bool,
) -> Result<(), String> {
    let ConstructionContext {
        content,
        city_id: city,
        city: c,
        facts,
        map,
        ..
    } = *context;
    let (rules, player) = (content.rules, content.player);
    let kind = wonder_fact_kind(map.game, Cow::Borrowed(kind));
    let kind = kind.as_ref();
    if !start_era_allowed {
        return Err("wonder unavailable for the selected Start Era".into());
    }
    if facts.completed_wonders.contains(kind) {
        return Err("wonder already completed".into());
    }
    if !facts.completed_wonders_known {
        uncertain.get_or_insert("world wonder completion claims unavailable".into());
    }
    if !c.territory.contains(&plot) || facts.protected_plots.contains(&plot) {
        return Err("invalid wonder placement".into());
    }
    let commitments = facts.own_wonders_in_progress.get(kind);
    let placed = facts.wonder_sites.get(&plot);
    let existing_front = continuing
        && placed.is_some_and(|site| {
            site.city == city && &site.kind == kind && site.status == ConstructionStatus::Placed
        });
    if rules.id == crate::content::STOCK_RULESET_ID
        && !existing_front
        && commitments.is_some_and(|&other| other != city)
    {
        return Err("another city already started this wonder".into());
    }
    if let Some(site) = placed {
        if site.city != city || &site.kind != kind || site.status != ConstructionStatus::Placed {
            return Err("plot reserved by another wonder site".into());
        }
        if map.contaminated(plot) {
            return Err("wonder construction is contaminated by fallout".into());
        }
        require(
            map.check(plot, |p| {
                p.owner == Some(c.owner)
                    && p.city.is_none()
                    && p.district.is_none()
                    && p.wonder.is_none()
            }),
            "wonder construction plot no longer available",
            uncertain,
        )?;
        // Initial placement and clearing were admitted atomically. Changes to
        // consumed features, adjacent resources, religion or buildings do not
        // require a second placement operation when this commitment resumes.
        return Ok(());
    }
    if rules.id != crate::content::STOCK_RULESET_ID && commitments.is_some() {
        return Err("another city already started this wonder".into());
    }
    if map.contaminated(plot) {
        return Err("wonder construction is contaminated by fallout".into());
    }
    match map.coastal_flooded(plot) {
        Some(true) => return Err("wonder cannot be placed on flooded Coastal Lowlands".into()),
        Some(false) => (),
        None => {
            uncertain.get_or_insert("Coastal Lowland flooding unconfirmed".into());
        }
    }
    // Keep the existing wonder clearing-technology admission profile even for
    // the two explicitly vegetation-retaining wonders.
    let tile = map.tile(plot);
    let technologies = context.technology_completions();
    check_feature_clearing(context, &technologies, false, tile, uncertain)?;
    require(
        check_tile(tile, |p| {
            p.resource.as_ref().is_none_or(|key| {
                map.resource_construction(rules, key)
                    .is_some_and(|resource| match resource.class {
                        ResourceClass::Bonus => resource.can_harvest(&technologies),
                        ResourceClass::Luxury => false,
                        ResourceClass::Strategic => {
                            resource.hidden_by_technology(&technologies)
                                && !facts.revealed_resources.contains(key.as_str())
                        }
                    })
            })
        }),
        "wonder resource cannot be removed or resource removal technology missing",
        uncertain,
    )?;

    let mountain = def.placement.contains(&WonderPlacement::Mountain);
    require(
        check_tile(tile, |p| {
            p.owner == Some(c.owner)
                && p.city.is_none()
                && p.district.is_none()
                && p.wonder.is_none()
                && (p.terrain != TileTerrain::Mountain || mountain)
                && p.feature != Some(Feature::Ice)
                && !map.natural_wonders.contains(&plot)
        }),
        "invalid wonder placement",
        uncertain,
    )?;
    let adjacent = map.geometry.neighbors(plot);
    let stock_water = map.discloses_stock_water_placement(rules, plot);
    let lake = |plot| {
        if stock_water {
            Check::from(crate::geography::is_lake(map.game, plot))
        } else {
            map.lake(plot)
        }
    };
    for placement in &def.placement {
        use WonderPlacement::*;
        let mut lake_boundary = false;
        let check = match placement {
            FoundedReligion => Check::from(player.religion.is_some()),
            Land => check_tile(tile, |p| {
                !super::is_water(p) && p.terrain != TileTerrain::Mountain
            }),
            Flat => check_tile(tile, |p| !p.hills),
            Hills => check_tile(tile, |p| p.hills),
            Water => check_tile(tile, super::is_water),
            Coast => {
                let coast = check_tile(tile, |p| p.terrain == TileTerrain::Coast);
                let lake = lake(plot);
                lake_boundary = coast == Check::Yes && lake == Check::Unknown;
                coast.and(lake.not())
            }
            Lake => {
                let lake = lake(plot);
                lake_boundary = lake == Check::Unknown && map.charted_water(plot) == Some(true);
                lake
            }
            Mountain => check_tile(tile, |p| p.terrain == TileTerrain::Mountain),
            AdjacentLand => map.any(adjacent.iter().copied(), |id| {
                map.check(id, |p| !super::is_water(p))
            }),
            AdjacentCoast if stock_water => Check::from(adjacent.iter().copied().any(|id| {
                map.game
                    .board
                    .get(id)
                    .is_some_and(|tile| stock_naval_water(map.game, id, tile))
                    && lake(id) == Check::No
            })),
            AdjacentCoast => map.any(adjacent.iter().copied(), |id| {
                let water = map.charted_water(id).map_or(Check::Unknown, Check::from);
                let lake = map.lake(id);
                lake_boundary |= water == Check::Yes && lake == Check::Unknown;
                water.and(lake.not())
            }),
            River | AdjacentRiver => check_tile(tile, |p| p.river),
            AdjacentMountain => map.any(adjacent.iter().copied(), |id| {
                map.check(id, |p| p.terrain == TileTerrain::Mountain)
            }),
            AdjacentDistrict(k) => map.any(adjacent.iter().copied(), |id| {
                if *k == DistrictKind::CityCenter {
                    Check::from(id == c.plot)
                } else {
                    map.district(rules, city, id, k.as_str(), false)
                }
            }),
            AdjacentBuilding(k) => map.any(adjacent.iter().copied(), |id| {
                map.district(rules, city, id, k, true)
            }),
            AdjacentDistrictWithBuilding(district, building) => {
                map.any(adjacent.iter().copied(), |id| {
                    map.district(rules, city, id, district.as_str(), false)
                        .and(map.district(rules, city, id, building, true))
                })
            }
            AdjacentBuildingEither(a, b) => map.any(adjacent.iter().copied(), |id| {
                map.district(rules, city, id, a, true)
                    .or(map.district(rules, city, id, b, true))
            }),
            AdjacentCapital => {
                Check::from(player.capital == Some(city) && adjacent.contains(&c.plot))
            }
            AdjacentResource(k) => {
                let may_be_masked = matches!(map.tiles, Tiles::Known { .. })
                    && match map.resources {
                        Some(resources) => resources.construction_by_key(k),
                        None => rules.resources.get(k).map(ResourceConstruction::by_name),
                    }
                    .is_some_and(|resource| resource.hidden_by_technology(&technologies));
                map.any(adjacent.iter().copied(), |id| match map.tile(id) {
                    Some(p) if !may_be_masked || p.resource.is_some() => {
                        Check::from(p.resource.as_deref() == Some(k))
                    }
                    _ => Check::Unknown,
                })
            }
            AdjacentImprovement(k) => map.any(adjacent.iter().copied(), |id| {
                map.check(id, |p| {
                    p.improvement
                        .as_ref()
                        .is_some_and(|i| i.kind == *k && !i.pillaged)
                })
            }),
            Feature(f) => check_tile(tile, |p| p.feature == Some(*f)),
            FeatureEither(a, b) => {
                check_tile(tile, |p| p.feature == Some(*a) || p.feature == Some(*b))
            }
            Terrain(t) => check_tile(tile, |p| p.terrain == *t),
            GrasslandOrPlains => check_tile(tile, |p| {
                matches!(p.terrain, TileTerrain::Grassland | TileTerrain::Plains)
            }),
            TundraOrSnow => check_tile(tile, |p| {
                matches!(p.terrain, TileTerrain::Tundra | TileTerrain::Snow)
            }),
            NotTundraSnow => check_tile(tile, |p| {
                !matches!(p.terrain, TileTerrain::Tundra | TileTerrain::Snow)
            }),
            ContinentDifferent => match (map.continent(plot), facts.original_capital_continent) {
                (Some(a), Some(b)) => Check::from(*a != b),
                _ => Check::Unknown,
            },
            AdjacentTwoHarbors => {
                let (mut count, mut unknown) = (0, 0);
                for id in &adjacent {
                    match map.tile(*id) {
                        Some(p) => {
                            if let Some(d) = p.district {
                                match map.districts.get(&d) {
                                    Some(d) if d.kind == DistrictKind::Harbor => count += 1,
                                    None => unknown += 1,
                                    _ => {}
                                }
                            }
                        }
                        None => unknown += 1,
                    }
                }
                if count >= 2 {
                    Check::Yes
                } else if count + unknown >= 2 {
                    Check::Unknown
                } else {
                    Check::No
                }
            }
            Canal => {
                let (plans, unknown) = canal_plans(context, plot);
                if !plans.is_empty() {
                    Check::Yes
                } else if unknown {
                    Check::Unknown
                } else {
                    Check::No
                }
            }
            Bridge => {
                let axes = map.bridge_axes(kind, plot);
                if !axes.certain.is_empty() {
                    Check::Yes
                } else if axes.possible.is_empty() {
                    Check::No
                } else {
                    Check::Unknown
                }
            }
        };
        if check == Check::Unknown && lake_boundary {
            *lake_boundary_unconfirmed = true;
            continue;
        }
        require_with(
            check,
            || format!("wonder {kind} placement requirement {placement:?} unmet"),
            uncertain,
        )?;
    }
    Ok(())
}

fn item_key(item: &Production) -> Option<PurchaseItem> {
    match item {
        Production::Unit(k) => Some(PurchaseItem::Unit(k.clone())),
        Production::Building(k) => Some(PurchaseItem::Building(k.clone())),
        Production::District { kind, .. } => Some(PurchaseItem::District(kind.clone())),
        _ => None,
    }
}

#[derive(Default)]
pub(crate) struct AcquisitionAssessment {
    uncertain: Option<String>,
    dam_river_unconfirmed: bool,
    lake_boundary_unconfirmed: bool,
    pub(crate) resource_payment: Option<ResourcePayment>,
    pub(crate) district_purchase: Option<DistrictPurchasePlan>,
}

pub(crate) const INSUFFICIENT_STRATEGIC_STOCK: &str = "insufficient strategic stock";

/// Additional recruitment gates for a successor of the same domain and rank.
/// Its predecessors already share the same coast and harbor requirement.
fn can_recruit_successor(
    content: &ContentAccess<'_>,
    units: Option<&crate::rules::compiled_units::CompiledUnitAccess<'_, '_, '_>>,
    city: &City,
    city_facts: &CityConstructionFacts,
    facts: &ConstructionFacts,
    order: &UnitOrder,
    method: AcquisitionMethod,
) -> bool {
    let (rules, player) = (content.rules, content.player);
    let compiled = units.and_then(|units| {
        units
            .entry_for(&order.kind)
            .map(|(_, entry)| (units, entry))
    });
    let def = match compiled {
        Some((_, entry)) => entry.definition,
        None => &rules.units[order.as_str()],
    };
    if matches!(
        order.as_str(),
        "great_prophet" | "naturalist" | "warrior_monk"
    ) || def.can_found && (player.kind != PlayerKind::Major || city.population < 2)
        || city.population < 2 && crate::production::is_stock_janissary(rules, order.as_str())
        || !compiled.map_or_else(
            || unit_economy::legacy_resource_requirement_met(player, def),
            |(units, entry)| units.resource_requirement_met(entry),
        )
    {
        return false;
    }
    let key = PurchaseItem::Unit(order.clone());
    if def.can_trade && !facts.available_trade_recruitment.contains(&order.kind)
        || facts.blocked_production.contains(&key)
        || !city_facts
            .unit_recruitment
            .get(order)
            .is_some_and(Result::is_ok)
    {
        return false;
    }
    match method {
        AcquisitionMethod::Purchase { .. } if def.class == UnitClass::Support => false,
        AcquisitionMethod::Purchase { faith } => city_facts
            .prices
            .get(&key)
            .is_some_and(|price| if faith { price.faith } else { price.gold }.is_some()),
        _ => true,
    }
}

fn unit_needs_booking(city: &City, item: &Production) -> bool {
    city.production_bank.exact_investment(item) <= crate::production::ProductionWork::ZERO
        && !city.production_bank.has_historical_payment(item)
}

fn new_unit_commitment(city: &City, item: &Production, method: AcquisitionMethod) -> bool {
    match method {
        AcquisitionMethod::Production
        | AcquisitionMethod::UpdatingUnit
        | AcquisitionMethod::RevoltBuildingSnapshot => false,
        AcquisitionMethod::Purchase { .. } => true,
        AcquisitionMethod::Selection | AcquisitionMethod::QueuePromotion => {
            unit_needs_booking(city, item)
        }
        AcquisitionMethod::Queue => {
            unit_needs_booking(city, item)
                || city.production.as_ref() == Some(item)
                || city.production_bank.queue.contains(item)
        }
    }
}

fn checks_unit_supersession(city: &City, item: &Production, method: AcquisitionMethod) -> bool {
    new_unit_commitment(city, item, method)
        || matches!(
            method,
            AcquisitionMethod::UpdatingUnit | AcquisitionMethod::QueuePromotion
        )
}

fn requires_separate_unit_recruitment(kind: &str, definition: &UnitDef) -> bool {
    definition.class == UnitClass::Religious
        || matches!(kind, "great_prophet" | "naturalist" | "warrior_monk")
}

fn eligibility(
    context: &ConstructionContext<'_>,
    item: &Production,
    method: AcquisitionMethod,
) -> Result<AcquisitionAssessment, String> {
    let ConstructionContext {
        content,
        city_id: city,
        city: c,
        city_facts: cf,
        facts,
        map,
        ..
    } = *context;
    let (rules, player) = (content.rules, content.player);
    let mut assessment = AcquisitionAssessment::default();
    let unknown = &mut assessment.uncertain;
    let scheduled = || {
        c.production
            .iter()
            .chain(c.production_bank.queue.iter())
            .filter(|_| matches!(method, AcquisitionMethod::Queue))
    };
    let working_or_scheduled = |district: &DistrictFacts<'_>| {
        !district.pillaged
            && (district.construction == ConstructionStatus::Complete
                || rules.id != crate::content::STOCK_RULESET_ID
                    && scheduled().any(|order| {
                        matches!(order, Production::District { plot, kind, .. }
                            if *plot == district.plot && *kind == district.kind)
                    }))
    };
    if !facts.blocked_production.is_empty()
        && item_key(item).is_some_and(|key| facts.blocked_production.contains(&key))
    {
        return Err("production blocked by world congress".into());
    }
    let requirements = match item {
        Production::Unit(k) => {
            let units = context.catalog.map(|catalog| catalog.unit_access(player));
            let compiled = units.as_ref().and_then(|units| units.entry_for(&k.kind));
            let d = match compiled {
                Some((_, entry)) => entry.definition,
                None => rules.units.get_kind(&k.kind).ok_or("unknown unit")?,
            };
            match (d.acquisition, method) {
                (UnitAcquisition::Specialized, _) => {
                    return Err("unit requires its specialized acquisition action".into());
                }
                (UnitAcquisition::GrantedOnly, _) => {
                    return Err("unit requires its explicit grant or recruitment action".into());
                }
                (
                    UnitAcquisition::PurchaseOnly,
                    AcquisitionMethod::Production
                    | AcquisitionMethod::UpdatingUnit
                    | AcquisitionMethod::Selection
                    | AcquisitionMethod::Queue
                    | AcquisitionMethod::QueuePromotion,
                ) => {
                    return Err("unit is available only through purchase".into());
                }
                _ => {}
            }
            gate(cf.unit_recruitment.get(k), unknown)?;
            // Stock training checks capacity when work arrives. Deployment needs
            // no second check once the order has finished training.
            if d.can_trade
                && !matches!(method, AcquisitionMethod::Production)
                && (!matches!(method, AcquisitionMethod::UpdatingUnit)
                    || rules.id == crate::content::STOCK_RULESET_ID)
                && !facts.available_trade_recruitment.contains(&k.kind)
            {
                return Err("trader capacity reached".into());
            }
            if requires_separate_unit_recruitment(k.as_str(), d) {
                return Err(
                    "religious units require explicit faith purchase or great person recruitment"
                        .into(),
                );
            }
            let available = match (units.as_ref(), compiled) {
                (Some(units), Some((id, entry))) => {
                    unit_economy::compiled_availability(units, id, entry)
                }
                _ => unit_economy::availability_for_definition(content, k.as_str(), d),
            };
            if !available.owned_identity {
                return Err("unit unavailable to this civilization".into());
            }
            if available.hard_obsolete {
                return Err("unit permanently obsolete".into());
            }
            if !available.unlocked {
                return Err("unit research requirements missing".into());
            }
            if d.can_found && (player.kind != PlayerKind::Major || c.population < 2) {
                return Err("settler requires major civilization and population two".into());
            }
            if c.population < 2 && crate::production::is_stock_janissary(rules, k.as_str()) {
                return Err("Janissary requires population two".into());
            }
            let stock = uses_stock_surface_recruitment(rules, k.as_str());
            let center_access = if d.domain != Domain::Sea {
                Check::No
            } else if stock {
                stock_naval_city_access(rules, c, map)
            } else {
                map.any(map.geometry.neighbors(c.plot), |id| {
                    map.check(id, super::is_water)
                })
            };
            if d.domain == Domain::Sea {
                let has_harbor = if stock {
                    c.districts
                        .iter()
                        .filter_map(|id| map.districts.get(id))
                        .any(|district| {
                            district.construction == ConstructionStatus::Complete
                                && stock_military_district(district.kind, Domain::Sea)
                        })
                } else {
                    deployment_district_plots(rules, c, map, DistrictKind::Harbor)
                        .next()
                        .is_some()
                };
                require(
                    Check::from(has_harbor).or(center_access),
                    "naval unit requires coastal city or Harbor",
                    unknown,
                )?;
            }
            if stock {
                require(
                    stock_training_available(rules, c, map, d, center_access),
                    "unit requires a recruiting site without enemy occupation, pillage, or fallout",
                    unknown,
                )?;
            }
            let new_commitment = new_unit_commitment(c, item, method);
            let resource_terms = cf.resource_terms();
            if checks_unit_supersession(c, item, method) {
                let derive = || {
                    unit_economy::fundable_training_successors(
                        content,
                        units.as_ref(),
                        k,
                        resource_terms,
                        context.speed_percent,
                    )
                };
                let derived;
                let successors = if let Some(projected) = context.fundable_successors {
                    projected
                } else {
                    derived = derive();
                    &derived
                };
                if successors.iter().any(|successor| {
                    can_recruit_successor(content, units.as_ref(), c, cf, facts, successor, method)
                }) {
                    return Err("unit superseded by a strategically affordable successor".into());
                }
                if new_commitment && !matches!(method, AcquisitionMethod::Queue) {
                    assessment.resource_payment =
                        resource_terms.cost(rules, d, k, context.speed_percent);
                    if !unit_economy::can_pay_available(
                        player,
                        assessment.resource_payment.as_ref(),
                    ) {
                        return Err(INSUFFICIENT_STRATEGIC_STOCK.into());
                    }
                }
            }
            let resource_met = match (units.as_ref(), compiled) {
                (Some(units), Some((_, entry))) => units.resource_requirement_met(entry),
                _ => unit_economy::legacy_resource_requirement_met(player, d),
            };
            if !resource_met {
                return Err("acquisition prerequisites unmet".into());
            }
            None
        }
        Production::Building(k) => {
            let (d, requirements, compiled) = match context.catalog {
                Some(catalog) => catalog
                    .building_admission_entry(k)
                    .map(|(d, requirements, admission)| (d, requirements, Some(admission))),
                None => rules.buildings.get(k.as_str()).map(|def| {
                    (
                        def,
                        AcquisitionPrerequisites::Named(&def.requirements),
                        None,
                    )
                }),
            }
            .ok_or("unknown building")?;
            let compiled = compiled.as_ref();
            let status = |buildings: &BuildingInventory| buildings.status_kind(k);
            gate(cf.building_restrictions.get(k), unknown)?;
            if !compiled.map_or_else(
                || content.available(ContentKind::Building, k),
                |entry| entry.available(player),
            ) {
                return Err("building unavailable to this civilization".into());
            }
            if compiled.map_or_else(
                || k.as_str() == "hydroelectric_dam",
                |entry| entry.hydroelectric_dam(),
            ) && map
                .districts
                .values()
                .any(|d| d.city == city && d.buildings.is_some_and(|b| status(b).is_some()))
            {
                return Err("Hydroelectric Dam already present in city".into());
            }
            let district = map
                .districts
                .values()
                .find(|district| {
                    district.city == city
                        && working_or_scheduled(district)
                        && compiled.map_or_else(
                            || {
                                civilization::is_kind(
                                    rules,
                                    ContentKind::District,
                                    district.kind.as_str(),
                                    d.district.as_str(),
                                )
                            },
                            |entry| entry.matches_district(&district.kind),
                        )
                })
                .ok_or("building district missing")?;
            if map.contaminated(district.plot) {
                return Err("building district is contaminated by fallout".into());
            }
            let buildings = district.buildings.ok_or("own building state unavailable")?;
            let scheduled_buildings = || {
                scheduled().filter_map(|order| match order {
                    Production::Building(key) => Some(key),
                    _ => None,
                })
            };
            if compiled.map_or_else(
                || {
                    buildings.installed().any(|actual| {
                        actual != k.as_str()
                            && civilization::infrastructure::same_family(
                                rules,
                                ContentKind::Building,
                                actual,
                                k,
                            )
                    })
                },
                |entry| entry.has_other_family_member(buildings),
            ) {
                return Err("building replacement family already present".into());
            }
            match status(buildings) {
                Some(BuildingStatus::Pillaged) => {
                    return Err("pillaged building requires repair production".into());
                }
                Some(BuildingStatus::Intact) => return Err("building already present".into()),
                None => {}
            }
            if !matches!(method, AcquisitionMethod::RevoltBuildingSnapshot) {
                let has_prerequisite = |base: &str| {
                    buildings
                        .unpillaged()
                        .map(String::as_str)
                        .chain(scheduled_buildings().map(BuildingKind::as_str))
                        .any(|actual| {
                            civilization::is_kind(rules, ContentKind::Building, actual, base)
                        })
                };
                if compiled.map_or_else(
                    || {
                        d.prerequisite_building
                            .as_deref()
                            .is_some_and(|base| !has_prerequisite(base))
                    },
                    |entry| entry.missing_prerequisite(buildings, scheduled_buildings()),
                ) {
                    return Err("prerequisite building missing".into());
                }
                if compiled.map_or_else(
                    || {
                        !d.prerequisite_building_any.is_empty()
                            && !d
                                .prerequisite_building_any
                                .iter()
                                .any(|base| has_prerequisite(base))
                    },
                    |entry| entry.missing_alternative(buildings, scheduled_buildings()),
                ) {
                    return Err("alternative prerequisite building missing".into());
                }
            }
            if compiled.map_or_else(
                || {
                    d.mutually_exclusive_buildings.iter().any(|base| {
                        buildings
                            .installed()
                            .map(String::as_str)
                            .chain(scheduled_buildings().map(BuildingKind::as_str))
                            .any(|actual| {
                                civilization::is_kind(rules, ContentKind::Building, actual, base)
                            })
                    })
                },
                |entry| entry.has_conflict(buildings, scheduled_buildings()),
            ) {
                return Err("mutually exclusive building already present".into());
            }
            Some(requirements)
        }
        Production::District { kind, plot, layout } => {
            let (placed, def) = district_placement(
                context,
                *plot,
                kind,
                unknown,
                &mut assessment.lake_boundary_unconfirmed,
                None,
                false,
            )?;
            // Completing a placed Dam resolves the race without rechecking
            // the river's placement veto. Selection and purchase still recheck.
            if *kind == DistrictKind::Dam
                && !(placed.is_some() && matches!(method, AcquisitionMethod::Production))
            {
                assessment.dam_river_unconfirmed =
                    map.dam(rules, c.owner, *plot, placed.is_some(), unknown)?;
            }
            if let DistrictLayout::NavalPassage { ports } = layout
                && !crate::canals::ports_valid(map.geometry, *plot, *ports)
            {
                return Err("malformed Canal ports".into());
            }
            let expected = if def.naval_passage {
                placed
                    .and_then(|id| map.districts.get(&id).map(|d| vec![d.layout.clone()]))
                    .or_else(|| {
                        crate::canals::ordinary_port_pairs(map.geometry, *plot, None, |id| {
                            map.tile(id).cloned()
                        })
                        .map(|pairs| {
                            pairs
                                .into_iter()
                                .map(|ports| DistrictLayout::NavalPassage { ports })
                                .collect()
                        })
                    })
            } else {
                Some(vec![DistrictLayout::SinglePlot])
            };
            if expected
                .as_ref()
                .is_some_and(|expected| !expected.contains(layout))
            {
                return Err("district layout does not match its legal connection".into());
            }
            if let AcquisitionMethod::Purchase { faith } = method {
                let currency = if faith {
                    Currency::Faith
                } else {
                    Currency::Gold
                };
                assessment.district_purchase = Some(assess_district_purchase(
                    context, *kind, *plot, placed, currency,
                )?);
            }
            return Ok(assessment);
        }
        Production::Wonder { kind, plot, layout } => {
            if facts
                .wonder_sites
                .get(plot)
                .is_some_and(|site| site.layout != *layout)
            {
                return Err("wonder construction layout cannot change".into());
            }
            let can_continue_at_original_site = rules.id == crate::content::STOCK_RULESET_ID
                && matches!(method, AcquisitionMethod::QueuePromotion);
            if !can_continue_at_original_site
                && c.production_bank.investments.iter().any(|entry| {
                    matches!(&entry.item, Production::Wonder {kind:k, .. } if k == kind && entry.item != *item)
                })
            {
                return Err("city is already constructing this wonder on another plot".into());
            }
            let (def, requirements, start_era_allowed) = match context.catalog {
                Some(catalog) => catalog.wonder_entry(kind).map(|wonder| {
                    (
                        wonder.definition,
                        wonder.requirements,
                        facts.start_era.allows_wonder_era(wonder.era),
                    )
                }),
                None => rules.wonders.get(kind.as_str()).map(|def| {
                    (
                        def,
                        AcquisitionPrerequisites::Named(&def.requirements),
                        facts.start_era.allows_wonder(rules, def),
                    )
                }),
            }
            .ok_or("unknown wonder")?;
            wonder_placement(
                context,
                *plot,
                kind,
                def,
                start_era_allowed,
                matches!(method, AcquisitionMethod::Production)
                    && c.production.as_ref() == Some(item),
                unknown,
                &mut assessment.lake_boundary_unconfirmed,
            )?;
            if def.has_canal_layout() {
                let WonderLayout::Canal(plan) = layout else {
                    return Err("Canal wonder requires an explicit layout".into());
                };
                if !plan.valid_shape(map.geometry, *plot) {
                    return Err("malformed Canal wonder footprint".into());
                }
                let (plans, uncertain) = canal_plans(context, *plot);
                if !plans.contains(plan) {
                    if uncertain {
                        unknown.get_or_insert("Canal wonder side placements unavailable".into());
                    } else {
                        return Err("invalid Canal wonder layout or side footprint".into());
                    }
                }
            } else if def.has_bridge_layout() {
                let WonderLayout::Bridge { axis } = layout else {
                    return Err("bridge requires an explicit axis".into());
                };
                if crate::bridges::endpoints(map.geometry, *plot, *axis).is_none() {
                    return Err("malformed bridge axis".into());
                }
                // A retained physical commitment is not reoriented on resume.
                if !facts.wonder_sites.contains_key(plot) {
                    let axes = map.bridge_axes(kind, *plot);
                    if !axes.possible.contains(axis) {
                        return Err("invalid bridge span".into());
                    }
                    if !axes.certain.contains(axis) {
                        unknown.get_or_insert("bridge span terrain unavailable".into());
                    }
                }
            } else if !matches!(layout, WonderLayout::SinglePlot) {
                return Err("wonder does not support the selected layout".into());
            }
            Some(requirements)
        }
        Production::Project(k) => {
            let kind = k.as_str();
            let (d, requirements, required_district) = match context.catalog {
                Some(catalog) => catalog.project_entry(k),
                None => rules.projects.get(kind).map(|def| {
                    (
                        def,
                        AcquisitionPrerequisites::Named(&def.requirements),
                        None,
                    )
                }),
            }
            .ok_or("unknown project")?;
            if facts.blocked_projects.contains(kind) {
                return Err("production blocked by world congress".into());
            }
            gate(cf.project_restrictions.get(k), unknown)?;
            let continuing = matches!(
                method,
                AcquisitionMethod::Production | AcquisitionMethod::QueuePromotion
            );
            if d.district.as_ref().is_some_and(|base| {
                !map.districts.values().any(|district| {
                    let installed = if continuing {
                        district.construction == ConstructionStatus::Complete
                    } else {
                        working_or_scheduled(district)
                    };
                    district.city == city
                        && installed
                        && context.catalog.map_or_else(
                            || {
                                civilization::is_kind(
                                    rules,
                                    ContentKind::District,
                                    district.kind.as_str(),
                                    base.as_str(),
                                )
                            },
                            |catalog| {
                                required_district.is_some_and(|id| {
                                    catalog
                                        .infrastructure()
                                        .matches_district(&district.kind, id)
                                })
                            },
                        )
                })
            }) {
                return Err("project district missing".into());
            }
            if SpaceProject::from_key(kind).is_some_and(|project| {
                !project.allows_in_ruleset(rules, player, context.expedition_destination)
            }) {
                return Err("space project sequence unmet".into());
            }
            if matches!(
                method,
                AcquisitionMethod::Selection | AcquisitionMethod::QueuePromotion
            ) && !(c.production_bank.exact_investment(item)
                <= crate::production::ProductionWork::ZERO
                && c.production_bank.has_historical_payment(item))
            {
                assessment.resource_payment = project_resource_quote(d, context.speed_percent);
                if !unit_economy::can_pay_available(player, assessment.resource_payment.as_ref()) {
                    return Err(INSUFFICIENT_STRATEGIC_STOCK.into());
                }
            }
            Some(requirements)
        }
        Production::Repair(target) => {
            use crate::tactics::RepairTarget;

            if matches!(method, AcquisitionMethod::Purchase { .. }) {
                return Err("repairs require city production".into());
            }
            let stock = rules.id == crate::content::STOCK_RULESET_ID;
            if matches!(target, RepairTarget::Wonder(_)) {
                crate::tactics::validate_repair(rules, map.game, city, target)?;
                return Ok(assessment);
            }
            let id = target.district().unwrap();
            let district = map
                .districts
                .get(&id)
                .filter(|d| d.city == city && c.districts.contains(&id))
                .ok_or("repair target belongs to another city")?;
            if district.construction != ConstructionStatus::Complete {
                return Err("unfinished district cannot be repaired".into());
            }
            // An existing district repair can proceed after new fallout.
            let continuing_district_repair = matches!(
                method,
                AcquisitionMethod::Production | AcquisitionMethod::QueuePromotion
            ) && matches!(target, RepairTarget::District(_));
            if !continuing_district_repair && map.contaminated(district.plot) {
                return Err("repair district is contaminated by fallout".into());
            }
            if (district.kind == DistrictKind::CityCenter
                && matches!(target, RepairTarget::District(_))
                || stock && matches!(target, RepairTarget::Building { .. }))
                && map.game.units.iter().any(|(id, unit)| {
                    unit.hp > 0
                        && unit.plot == district.plot
                        && crate::systems::is_at_war(map.game, c.owner, unit.owner)
                        && !crate::espionage::is_covert_unit(map.game, id)
                        && !crate::trade::is_trader(&unit.kind)
                        && (matches!(map.tiles, Tiles::Truth(_))
                            || crate::visibility::unit_visible(rules, map.game, c.owner, id))
                        && rules.units.get(unit.kind.as_str()).is_some_and(|def| {
                            def.domain != crate::rules::Domain::Air
                                && def.class != crate::rules::UnitClass::Religious
                        })
                })
            {
                let location = if district.kind == DistrictKind::CityCenter {
                    "City Center"
                } else {
                    "Building"
                };
                return Err(format!(
                    "{location} repair is blocked by an occupying enemy"
                ));
            }
            match target {
                RepairTarget::District(_) if district.pillaged => {}
                RepairTarget::District(_) => {
                    return Err("district is intact".into());
                }
                RepairTarget::Building { building, .. } => {
                    if building == "palace" {
                        return Err("the Palace cannot be repaired manually".into());
                    }
                    if district.pillaged {
                        return Err("repair district before its buildings".into());
                    }
                    let buildings = district.buildings.ok_or("own building state unavailable")?;
                    if !buildings.is_pillaged(building) {
                        return Err("building is intact or not present".into());
                    }
                    let kind = BuildingKind::from(building);
                    let (def, requirements) = match context.catalog {
                        Some(catalog) => catalog.building_entry(&kind),
                        None => rules
                            .buildings
                            .get(building)
                            .map(|def| (def, AcquisitionPrerequisites::Named(&def.requirements))),
                    }
                    .ok_or("unknown repair building")?;
                    if stock
                        && !crate::congress::production_allowed(
                            rules,
                            map.game,
                            &Production::Building(kind),
                        )
                    {
                        return Err("production blocked by world congress".into());
                    }
                    if stock && !requirements.research_met(player) {
                        return Err("repair prerequisites unmet".into());
                    }
                    if stock && flood_at(map.game, district.plot) {
                        return Err("Building repair plot is flooded".into());
                    }
                    if !crate::tactics::repair_building_prerequisites_met(rules, buildings, def) {
                        return Err("repair prerequisite building first".into());
                    }
                }
                RepairTarget::Wonder(_) => unreachable!("handled Wonder repair"),
            }
            return Ok(assessment);
        }
    };
    if !requirements.is_none_or(|requirements| requirements.met(player)) {
        return Err("acquisition prerequisites unmet".into());
    }
    if let AcquisitionMethod::Purchase { faith } = method
        && assessment.district_purchase.is_none()
    {
        let key = item_key(item).ok_or("item cannot be purchased")?;
        match cf.prices.get(&key) {
            Some(price) => {
                if (if faith { price.faith } else { price.gold }).is_none() {
                    return Err("item cannot be purchased with this currency".into());
                }
            }
            None => {
                unknown.get_or_insert("purchase price unavailable".into());
            }
        }
    }
    Ok(assessment)
}
fn deployment_layers_conflict(existing: OccupancyLayer, incoming: OccupancyLayer) -> bool {
    // Recruitment also reserves the Civilian and Support slots beside a Religious unit.
    match (existing, incoming) {
        (OccupancyLayer::Religious, layer) | (layer, OccupancyLayer::Religious) => {
            matches!(
                layer,
                OccupancyLayer::Civilian | OccupancyLayer::Support | OccupancyLayer::Religious
            )
        }
        _ => existing == incoming,
    }
}
fn land_deployment_terrain(p: &Plot) -> bool {
    !matches!(
        p.terrain,
        TileTerrain::Coast | TileTerrain::Ocean | TileTerrain::Mountain
    )
}
fn deployment_district_plots<'a>(
    rules: &'a Ruleset,
    c: &'a City,
    map: &'a PlacementMap<'_>,
    family: DistrictKind,
) -> impl Iterator<Item = PlotId> + 'a {
    c.districts
        .iter()
        .filter_map(move |id| map.districts.get(id))
        .filter(move |d| {
            d.construction == ConstructionStatus::Complete
                && !d.pillaged
                && civilization::is_kind(
                    rules,
                    ContentKind::District,
                    d.kind.as_str(),
                    family.as_str(),
                )
        })
        .map(|d| d.plot)
}
fn deployment_candidates(
    rules: &Ruleset,
    c: &City,
    key: &str,
    map: &PlacementMap<'_>,
    recruitment: bool,
) -> Vec<PlotId> {
    if crate::trade::is_trader(key) {
        return vec![c.plot];
    }
    let mut plots = Vec::new();
    if let Some(d) = rules.units.get(key) {
        match d.domain {
            Domain::Sea => {
                for harbor in deployment_district_plots(rules, c, map, DistrictKind::Harbor) {
                    plots.push(harbor);
                    plots.extend(map.geometry.neighbors(harbor));
                }
            }
            Domain::Land
                if recruitment
                    && !matches!(
                        d.class,
                        UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
                    ) =>
            {
                plots.extend(deployment_district_plots(
                    rules,
                    c,
                    map,
                    DistrictKind::Encampment,
                ));
            }
            _ => {}
        }
    }
    plots.push(c.plot);
    plots.extend(map.geometry.neighbors(c.plot));
    plots
}
#[derive(Clone, Copy)]
struct DeploymentOccupant {
    owner: PlayerId,
    plot: PlotId,
    layer: Option<OccupancyLayer>,
    covert: bool,
    blocks_airbase: bool,
    bridge_surface: Option<bool>,
}

fn deployment_occupants<'a>(
    rules: &Ruleset,
    units: impl Iterator<Item = (PlayerId, PlotId, &'a str, bool, i32)>,
    people: impl Iterator<Item = GreatPersonOccupant>,
    bridge_deck: impl Fn(PlotId) -> bool,
) -> Vec<DeploymentOccupant> {
    units
        .map(|(owner, plot, kind, embarked, hp)| DeploymentOccupant {
            owner,
            plot,
            layer: OccupancyLayer::for_unit(rules, kind, embarked),
            covert: kind == "spy",
            blocks_airbase: hp > 0 && !embarked && crate::air::blocking_surface_unit(rules, kind),
            bridge_surface: bridge_deck(plot)
                .then(|| crate::bridges::deck_unit(rules, kind, embarked)),
        })
        .chain(people.map(|p| DeploymentOccupant {
            owner: p.owner,
            plot: p.plot,
            layer: Some(OccupancyLayer::Civilian),
            covert: false,
            blocks_airbase: false,
            bridge_surface: bridge_deck(p.plot).then_some(p.land_surface),
        }))
        .collect()
}

fn truth_deployment_occupants(rules: &Ruleset, game: &Game) -> Vec<DeploymentOccupant> {
    deployment_occupants(
        rules,
        game.units
            .iter()
            .map(|(_, u)| (u.owner, u.plot, u.kind.as_str(), u.embarked, u.hp)),
        great_person_occupants(game, |_| true),
        |plot| crate::bridges::deck(rules, game, plot),
    )
}

fn deployment_occupancy_blocks(
    occupants: &[DeploymentOccupant],
    incoming: OccupancyLayer,
    owner: PlayerId,
    plot: PlotId,
    land: bool,
    recruitment: bool,
) -> bool {
    occupants.iter().any(|unit| {
        unit.plot == plot
            && unit.bridge_surface.is_none_or(|surface| land == surface)
            && !unit.covert
            && !incoming.shares_tile_as_trader(unit.layer)
            && (unit.owner != owner
                || unit.layer.is_some_and(|existing| {
                    if recruitment {
                        deployment_layers_conflict(existing, incoming)
                    } else {
                        existing == incoming
                    }
                }))
    })
}

fn deployment_slot(
    rules: &Ruleset,
    c: &City,
    key: &str,
    map: &PlacementMap<'_>,
    occupants: &[DeploymentOccupant],
    plot: PlotId,
) -> Check {
    if key == "spy" {
        return Check::from(plot == c.plot);
    }
    let Some(d) = rules.units.get(key) else {
        return Check::No;
    };
    let incoming = OccupancyLayer::for_definition(key, d, false);
    if deployment_occupancy_blocks(
        occupants,
        incoming,
        c.owner,
        plot,
        d.domain == Domain::Land,
        true,
    ) {
        return Check::No;
    }
    map.check(plot, |p| {
        p.owner.is_none_or(|owner| owner == c.owner)
            && match d.domain {
                Domain::Land => land_deployment_terrain(p),
                Domain::Sea => {
                    super::is_navigable_water(p)
                        || p.city.is_some()
                            && map.any(map.geometry.neighbors(plot), |id| {
                                map.check(id, super::is_navigable_water)
                            }) == Check::Yes
                }
                Domain::Air => unreachable!("aircraft use base slots"),
            }
    })
}

fn air_deployment_slot(
    owner: PlayerId,
    plot: PlotId,
    tile: Option<&Plot>,
    occupants: &[DeploymentOccupant],
) -> Check {
    if occupants.iter().any(|unit| {
        unit.owner != owner
            && !unit.covert
            && unit.layer != Some(OccupancyLayer::Trader)
            && unit.plot == plot
    }) {
        return Check::No;
    }
    tile.map_or(Check::Unknown, |p| {
        Check::from(p.owner.is_none_or(|actor| actor == owner))
    })
}

/// Candidate sites and slot checks shared by execution and policy observations.
pub(crate) struct GreatPersonPlacement<'a> {
    map: PlacementMap<'a>,
    occupants: Vec<DeploymentOccupant>,
}

impl<'a> GreatPersonPlacement<'a> {
    pub(crate) fn truth(rules: &Ruleset, game: &'a Game) -> Self {
        Self {
            map: truth_map(game),
            occupants: truth_deployment_occupants(rules, game),
        }
    }

    fn candidates(
        &self,
        rules: &Ruleset,
        city: &City,
        admiral: bool,
        source: Option<PlotId>,
    ) -> impl Iterator<Item = (PlotId, Check)> {
        Self::candidate_checks(&self.map, rules, city, admiral, source, move |plot| {
            deployment_occupancy_blocks(
                &self.occupants,
                OccupancyLayer::Civilian,
                city.owner,
                plot,
                !admiral,
                source.is_none(),
            )
        })
    }

    fn candidate_checks(
        map: &PlacementMap<'_>,
        rules: &Ruleset,
        city: &City,
        admiral: bool,
        source: Option<PlotId>,
        blocks: impl Fn(PlotId) -> bool,
    ) -> impl Iterator<Item = (PlotId, Check)> {
        let recruitment = source.is_none();
        let mut choices = Vec::new();
        let mut adjacent = map.geometry.neighbors(city.plot);
        adjacent.sort_unstable();
        if admiral {
            let mut harbors: Vec<_> =
                deployment_district_plots(rules, city, map, DistrictKind::Harbor)
                    .map(|plot| (plot, map.check(plot, super::is_navigable_water)))
                    .collect();
            harbors.sort_unstable_by_key(|(plot, _)| *plot);
            choices.extend(harbors);
            let coast = map.any(adjacent.iter().copied(), |plot| {
                map.check(plot, super::is_navigable_water)
            });
            choices.push((city.plot, coast));
            if recruitment {
                choices.extend(adjacent.into_iter().map(|plot| {
                    (
                        plot,
                        map.check(plot, |tile| {
                            tile.terrain == TileTerrain::Coast && super::is_navigable_water(tile)
                        }),
                    )
                }));
            }
        } else {
            choices.push((city.plot, map.check(city.plot, land_deployment_terrain)));
            if recruitment {
                choices.extend(
                    adjacent
                        .into_iter()
                        .map(|plot| (plot, map.check(plot, land_deployment_terrain))),
                );
            }
        }
        choices.into_iter().filter_map(move |(plot, terrain)| {
            if source == Some(plot) || blocks(plot) {
                return None;
            }
            let territory = map.check(plot, |tile| {
                tile.owner.is_none_or(|owner| owner == city.owner)
            });
            Some((plot, territory.and(terrain)))
        })
    }

    pub(crate) fn destination(
        &self,
        rules: &Ruleset,
        city: &City,
        admiral: bool,
        source: Option<PlotId>,
    ) -> Option<PlotId> {
        self.candidates(rules, city, admiral, source)
            .find_map(|(plot, check)| (check == Check::Yes).then_some(plot))
    }

    fn candidate_availability(candidates: impl Iterator<Item = (PlotId, Check)>) -> Option<bool> {
        let check = candidates.fold(Check::No, |prior, (_, check)| prior.or(check));
        match check {
            Check::Yes => Some(false),
            Check::Unknown => Some(true),
            Check::No => None,
        }
    }
}

pub(crate) fn project_resource_quote(
    def: &ProjectDef,
    speed_percent: u32,
) -> Option<ResourcePayment> {
    def.start_resource.clone().map(|mut payment| {
        payment.amount = unit_economy::scale_resource_cost(payment.amount, speed_percent);
        payment
    })
}

fn truth_acquisition_assessment(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
    method: AcquisitionMethod,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> Result<AcquisitionAssessment, String> {
    let c = game.cities.get(city).ok_or("unknown city")?;
    let player = game.players.get(c.owner).ok_or("unknown owner")?;
    let content = ContentAccess::new(rules, player);
    let speed_percent = crate::environment::speed_percent(game);
    let quotes = super::PurchaseQuotes::new(rules, game, c.owner);
    let successors = if let Production::Unit(order) = item
        && checks_unit_supersession(c, item, method)
    {
        let city_quotes = quotes.for_city(city).ok_or("unknown city")?;
        unit_economy::fundable_training_successors(
            &content,
            catalog.map(|catalog| catalog.unit_access(player)).as_ref(),
            order,
            city_quotes.resource_terms(needs_seaport_resource_fact(rules, order)),
            speed_percent,
        )
    } else {
        Vec::new()
    };
    let successor_items: Vec<_> = successors.iter().cloned().map(Production::Unit).collect();
    let orders = std::iter::once(item).chain(&successor_items);
    let mut cf = city_facts(&quotes, city, orders.clone()).ok_or("unknown city")?;
    if matches!(item, Production::District { .. })
        && matches!(method, AcquisitionMethod::Purchase { .. })
    {
        cf.district_purchase = district_purchase_terms(rules, game, city);
    }
    let mut facts = placement_facts(rules, game, c.owner, city);
    if matches!(item, Production::District { .. }) {
        facts.district_pricing = crate::district_pricing::context(rules, game, c.owner);
    }
    if !matches!(method, AcquisitionMethod::Production) {
        let mut trade_orders = orders
            .filter_map(|item| trade_capable_order(rules, item))
            .peekable();
        if trade_orders.peek().is_some() {
            let capacity = TraderRecruitmentCapacity::new(rules, game, c.owner);
            facts.available_trade_recruitment.extend(
                trade_orders
                    .filter(|kind| capacity.is_available(city, kind))
                    .cloned(),
            );
        }
    }
    facts.protected_plots.extend(
        c.territory
            .iter()
            .copied()
            .filter(|p| crate::culture::protected_plot(game, *p)),
    );
    if !crate::congress::production_allowed(rules, game, item) {
        return Err("production blocked by world congress".into());
    }
    for item in &successor_items {
        if !crate::congress::production_allowed(rules, game, item)
            && let Some(key) = item_key(item)
        {
            facts.blocked_production.insert(key);
        }
    }
    let mut map = truth_map(game);
    map.resources = catalog.map(ConstructionCatalog::resources);
    let context = ConstructionContext {
        catalog,
        content: &content,
        city_id: city,
        city: c,
        city_facts: &cf,
        facts: &facts,
        map: &map,
        expedition_destination: expedition_destination(game),
        speed_percent,
        fundable_successors: Some(&successors),
    };
    let assessment = eligibility(&context, item, method)?;
    if let Some(reason) = assessment.uncertain {
        return Err(format!("incomplete placement context: {reason}"));
    }
    Ok(assessment)
}
/// Construction eligibility for free building effects. No currency or price gate.
pub(crate) fn truth_can_construct_building(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: &str,
) -> Result<(), String> {
    truth_acquisition_assessment(
        rules,
        game,
        city,
        &Production::Building(game.building_kind_for_key(key)),
        AcquisitionMethod::Production,
        None,
    )
    .map(|_| ())
}

/// Available Panama axes, from current authoritative local placement facts.
pub fn canal_wonder_plans(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    plot: PlotId,
) -> Vec<crate::canals::CanalPlan> {
    let Some(c) = game.cities.get(city) else {
        return vec![];
    };
    let Some(player) = game.players.get(c.owner) else {
        return vec![];
    };
    let quotes = super::PurchaseQuotes::new(rules, game, c.owner);
    let Some(cf) = city_facts(&quotes, city, &[]) else {
        return vec![];
    };
    let facts = placement_facts(rules, game, c.owner, city);
    let map = truth_map(game);
    let context = ConstructionContext {
        catalog: None,
        content: &ContentAccess::new(rules, player),
        city_id: city,
        city: c,
        city_facts: &cf,
        facts: &facts,
        map: &map,
        expedition_destination: expedition_destination(game),
        speed_percent: crate::environment::speed_percent(game),
        fundable_successors: None,
    };
    canal_plans(&context, plot).0
}

pub(crate) fn truth_wonder_placement(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    kind: &str,
    plot: PlotId,
) -> Result<(), String> {
    let c = game.cities.get(city).ok_or("unknown city")?;
    let player = game.players.get(c.owner).ok_or("unknown owner")?;
    let quotes = super::PurchaseQuotes::new(rules, game, c.owner);
    let cf = city_facts(&quotes, city, &[]).ok_or("unknown city")?;
    let mut facts = placement_facts(rules, game, c.owner, city);
    if crate::culture::protected_plot(game, plot) {
        facts.protected_plots.insert(plot);
    }
    let map = truth_map(game);
    let context = ConstructionContext {
        catalog: None,
        content: &ContentAccess::new(rules, player),
        city_id: city,
        city: c,
        city_facts: &cf,
        facts: &facts,
        map: &map,
        expedition_destination: expedition_destination(game),
        speed_percent: crate::environment::speed_percent(game),
        fundable_successors: None,
    };
    let mut uncertain = None;
    let def = rules.wonders.get(kind).ok_or("unknown wonder")?;
    wonder_placement(
        &context,
        plot,
        &kind.into(),
        def,
        facts.start_era.allows_wonder(rules, def),
        false,
        &mut uncertain,
        &mut false,
    )?;
    if let Some(reason) = uncertain {
        return Err(format!("incomplete placement context: {reason}"));
    }
    Ok(())
}

pub(super) fn truth_can_acquire(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
    method: AcquisitionMethod,
) -> Result<(), String> {
    truth_acquisition_assessment(rules, game, city, item, method, None).map(|_| ())
}

pub(crate) fn selection_payment(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
    from_queue: bool,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> Result<Option<ResourcePayment>, String> {
    let method = if from_queue {
        AcquisitionMethod::QueuePromotion
    } else {
        AcquisitionMethod::Selection
    };
    truth_acquisition_assessment(rules, game, city, item, method, catalog)
        .map(|assessment| assessment.resource_payment)
}

pub(crate) fn check_active_unit_training(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
) -> Result<(), String> {
    truth_can_acquire(rules, game, city, item, AcquisitionMethod::UpdatingUnit)
}

pub(crate) fn check_revolt_building_snapshot(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    building: &str,
) -> Result<(), String> {
    truth_can_acquire(
        rules,
        game,
        city,
        &Production::Building(game.building_kind_for_key(building)),
        AcquisitionMethod::RevoltBuildingSnapshot,
    )
}

pub(crate) fn truth_can_enqueue(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> Result<(), String> {
    truth_acquisition_assessment(rules, game, city, item, AcquisitionMethod::Queue, catalog)
        .map(|_| ())
}

pub(super) fn truth_purchase_assessment(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
    faith: bool,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> Result<AcquisitionAssessment, String> {
    truth_acquisition_assessment(
        rules,
        game,
        city,
        item,
        AcquisitionMethod::Purchase { faith },
        catalog,
    )
}

pub(super) fn truth_can_place_district(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    plot: PlotId,
    kind: DistrictKind,
) -> Result<(), String> {
    truth_can_acquire(
        rules,
        game,
        city,
        &Production::District {
            kind,
            plot,
            layout: Default::default(),
        },
        AcquisitionMethod::Selection,
    )
}
pub(crate) fn uses_stock_surface_recruitment(rules: &Ruleset, key: &str) -> bool {
    rules.id == crate::content::STOCK_RULESET_ID
        && rules.units.get(key).is_some_and(|definition| {
            definition.domain != Domain::Air
                && definition.class != UnitClass::Religious
                && matches!(
                    definition.acquisition,
                    UnitAcquisition::Trainable | UnitAcquisition::PurchaseOnly
                )
        })
}

fn stock_military_district(kind: DistrictKind, domain: Domain) -> bool {
    match domain {
        Domain::Land => matches!(
            kind,
            DistrictKind::Encampment | DistrictKind::Ikanda | DistrictKind::Thanh
        ),
        Domain::Sea => matches!(
            kind,
            DistrictKind::Harbor | DistrictKind::RoyalNavyDockyard | DistrictKind::Cothon
        ),
        Domain::Air => false,
    }
}

fn stock_military_districts<'a>(
    game: &'a Game,
    city: &'a City,
    domain: Domain,
) -> impl Iterator<Item = &'a District> {
    city.districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .filter(move |district| {
            district.construction == ConstructionStatus::Complete
                && stock_military_district(district.kind, domain)
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StockUnitLayer {
    Default,
    Religious,
}

impl StockUnitLayer {
    fn for_definition(definition: &UnitDef) -> Self {
        if definition.class == UnitClass::Religious {
            Self::Religious
        } else {
            Self::Default
        }
    }
}

fn stock_plot_occupants<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    plot: PlotId,
    layer: StockUnitLayer,
) -> impl Iterator<Item = (UnitId, &'a Unit, &'a UnitDef)> {
    game.units.iter().filter_map(move |(id, unit)| {
        if unit.plot != plot
            || unit.kind == "spy"
            || crate::trade::is_trader(&unit.kind)
            || crate::religion::religious_kind(unit.kind.as_str())
                != (layer == StockUnitLayer::Religious)
        {
            return None;
        }
        Some((id, unit, rules.units.get_kind(&unit.kind)?))
    })
}

fn stock_combatant(definition: &UnitDef) -> bool {
    definition.class != UnitClass::Religious
        && (definition.melee > 0 || definition.ranged > 0 || definition.bombard > 0)
}

pub(crate) fn stock_enemy_occupies(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    plot: PlotId,
    includes: impl Fn(UnitId) -> bool,
) -> bool {
    stock_plot_occupants(rules, game, plot, StockUnitLayer::Default).any(
        |(id, unit, definition)| {
            unit.hp > 0
                && definition.domain != Domain::Air
                && stock_combatant(definition)
                && crate::systems::is_at_war(game, owner, unit.owner)
                && includes(id)
        },
    )
}

fn stock_naval_water(game: &Game, plot: PlotId, tile: &Plot) -> bool {
    super::is_navigable_water(tile) && crate::geography::passable(game, plot)
}

fn stock_naval_city_access(rules: &Ruleset, city: &City, map: &PlacementMap<'_>) -> Check {
    match map.tiles {
        Tiles::Truth(_) => Check::from(crate::canals::naval_access(rules, map.game, city.plot)),
        Tiles::Known { .. } => city.naval_access.map_or_else(
            || {
                // A legacy city without a stored value only resolves from visible neighbors.
                map.any(map.geometry.neighbors(city.plot), |id| {
                    map.check(id, |tile| stock_naval_water(map.game, id, tile))
                })
            },
            Check::from,
        ),
    }
}

pub(crate) fn stock_recruitment_terrain(game: &Game, plot: PlotId, domain: Domain) -> bool {
    game.board.get(plot).is_some_and(|tile| match domain {
        Domain::Land => land_deployment_terrain(tile) && crate::geography::passable(game, plot),
        Domain::Sea => stock_naval_water(game, plot, tile),
        Domain::Air => false,
    })
}

#[derive(Clone, Copy)]
struct StockTrainingSite {
    pillaged: Check,
    contaminated: Check,
    occupied: Check,
}

fn stock_training_site(
    rules: &Ruleset,
    city: &City,
    map: &PlacementMap<'_>,
    kind: DistrictKind,
) -> StockTrainingSite {
    let districts = || {
        city.districts
            .iter()
            .filter_map(|id| map.districts.get(id))
            .filter(|district| district.kind == kind)
    };
    let first_district = districts().next();
    let first_plot = first_district
        .map(|district| district.plot)
        .or_else(|| (kind == DistrictKind::CityCenter).then_some(city.plot));
    let contaminated = |plot| map.check(plot, |_| map.contaminated(plot));
    let fallout = if first_district.is_some() {
        map.any(districts().map(|district| district.plot), contaminated)
    } else {
        first_plot.map_or(Check::No, contaminated)
    };
    let occupied = first_plot.map_or(Check::No, |plot| {
        map.check(plot, |_| {
            stock_enemy_occupies(rules, map.game, city.owner, plot, |id| {
                matches!(map.tiles, Tiles::Truth(_))
                    || crate::visibility::unit_visible(rules, map.game, city.owner, id)
            })
        })
    });
    StockTrainingSite {
        pillaged: Check::from(
            first_district.is_some() && districts().all(|district| district.pillaged),
        ),
        contaminated: fallout,
        occupied,
    }
}

fn stock_training_available(
    rules: &Ruleset,
    city: &City,
    map: &PlacementMap<'_>,
    definition: &UnitDef,
    center_access: Check,
) -> Check {
    let center = stock_training_site(rules, city, map, DistrictKind::CityCenter);
    let inland = if definition.domain == Domain::Sea {
        center_access.not()
    } else {
        Check::No
    };
    let mut sites = city
        .districts
        .iter()
        .filter_map(|id| map.districts.get(id))
        .filter(|district| {
            stock_combatant(definition)
                && district.construction == ConstructionStatus::Complete
                && stock_military_district(district.kind, definition.domain)
        })
        .peekable();
    // Each completed military district type contributes its conditions against the Center.
    let status = if sites.peek().is_some() {
        sites.fold(
            StockTrainingSite {
                pillaged: Check::No,
                contaminated: Check::No,
                occupied: Check::No,
            },
            |prior, district| {
                let site = stock_training_site(rules, city, map, district.kind);
                StockTrainingSite {
                    pillaged: prior
                        .pillaged
                        .or(site.pillaged.and(center.pillaged.or(inland))),
                    contaminated: prior
                        .contaminated
                        .or(site.contaminated.and(center.contaminated.or(inland))),
                    occupied: prior
                        .occupied
                        .or(site.occupied.and(center.occupied.or(inland))),
                }
            },
        )
    } else {
        StockTrainingSite {
            occupied: Check::No,
            ..center
        }
    };
    let blocked = status.occupied.or(if definition.charges > 0 {
        status.pillaged.and(status.contaminated.not())
    } else {
        status.pillaged.or(status.contaminated)
    });
    blocked.not()
}

pub(crate) fn stock_late_land_training_available(
    rules: &Ruleset,
    game: &Game,
    city: &City,
    definition: &UnitDef,
) -> bool {
    stock_training_available(rules, city, &truth_map(game), definition, Check::No) == Check::Yes
}

pub(crate) fn stock_recruitment_slot_free(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    definition: &UnitDef,
) -> bool {
    stock_recruitment_slot_free_with(rules, game, plot, definition, |_| true, |_, _| true)
}

fn stock_recruitment_slot_free_with(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    definition: &UnitDef,
    includes_unit: impl Fn(UnitId) -> bool,
    includes_person: impl Fn(PlayerId, PlotId) -> bool,
) -> bool {
    let layer = StockUnitLayer::for_definition(definition);
    let class = definition.formation_class();
    !stock_plot_occupants(rules, game, plot, layer).any(|(id, _, occupant)| {
        occupant.domain == definition.domain
            && occupant.formation_class() == class
            && includes_unit(id)
    }) && !(layer == StockUnitLayer::Default
        && class == FormationClass::Civilian
        && game.systems.culture.people.iter().any(|person| {
            person.on_map().is_some_and(|(at, _)| at == plot)
                && (if crate::culture::person_is_admiral(person) {
                    definition.domain == Domain::Sea
                } else {
                    definition.domain == Domain::Land
                })
                && includes_person(person.owner, plot)
        }))
}

/// Factory occupancy checks formation class in the incoming unit's map layer.
pub(crate) fn stock_recruitment_formation_occupies(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    definition: &UnitDef,
) -> bool {
    stock_plot_occupants(
        rules,
        game,
        plot,
        StockUnitLayer::for_definition(definition),
    )
    .any(|(_, _, other)| other.formation_class() == definition.formation_class())
}

/// The purchase command tests City Center and military district slots before payment.
pub(crate) fn stock_purchase_deployment_available(
    rules: &Ruleset,
    game: &Game,
    id: CityId,
    key: &str,
) -> bool {
    let Some(city) = game.cities.get(id) else {
        return false;
    };
    let Some(definition) = rules.units.get(key) else {
        return false;
    };
    stock_purchase_site_available(
        game,
        city,
        StockPurchaseUnit::new(key, definition),
        || crate::canals::naval_access(rules, game, city.plot),
        |plot| stock_recruitment_slot_free(rules, game, plot, definition),
        |plot| stock_enemy_occupies(rules, game, city.owner, plot, |_| true),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct StockPurchaseUnit {
    domain: Domain,
    class: FormationClass,
    uses_military_district: bool,
    ignores_slot_occupancy: bool,
}

impl StockPurchaseUnit {
    fn new(key: &str, definition: &UnitDef) -> Self {
        Self {
            domain: definition.domain,
            class: definition.formation_class(),
            uses_military_district: definition.melee > 0,
            ignores_slot_occupancy: key == "spy" || crate::trade::is_trader(key),
        }
    }
}

fn stock_purchase_site_available(
    game: &Game,
    city: &City,
    unit: StockPurchaseUnit,
    naval_center_access: impl FnOnce() -> bool,
    slot_free: impl Fn(PlotId) -> bool,
    enemy_occupies: impl Fn(PlotId) -> bool,
) -> bool {
    let free = |plot| unit.ignores_slot_occupancy || slot_free(plot);
    let military_districts = || stock_military_districts(game, city, unit.domain);
    if unit.uses_military_district
        && military_districts().any(|district| {
            !district.pillaged
                && !city
                    .districts
                    .iter()
                    .filter_map(|id| game.districts.get(*id))
                    .find(|first| first.kind == district.kind)
                    .is_some_and(|first| enemy_occupies(first.plot))
                && free(district.plot)
        })
    {
        return true;
    }
    let center_eligible = match unit.domain {
        Domain::Land => true,
        Domain::Sea => military_districts().next().is_some() || naval_center_access(),
        Domain::Air => false,
    };
    center_eligible && free(city.plot)
}

fn stock_recruitment_plot(rules: &Ruleset, game: &Game, city: &City, key: &str) -> Option<PlotId> {
    let definition = rules.units.get(key)?;
    let warrior_monk = key == "warrior_monk";
    let site = stock_factory_site(rules, game, city, definition, warrior_monk);
    if warrior_monk {
        return stock_recruitment_terrain(game, site, definition.domain).then_some(site);
    }
    let eligible = game.board.get(site).is_some_and(|tile| {
        tile.feature != Some(Feature::Ice)
            && crate::geography::passable(game, site)
            && match definition.domain {
                Domain::Land => land_deployment_terrain(tile),
                Domain::Sea => {
                    super::is_water(tile)
                        || land_deployment_terrain(tile)
                            && crate::canals::naval_access(rules, game, site)
                }
                Domain::Air => false,
            }
    });
    eligible.then_some(site)
}

fn stock_factory_site(
    rules: &Ruleset,
    game: &Game,
    city: &City,
    definition: &UnitDef,
    warrior_monk: bool,
) -> PlotId {
    if definition.melee <= 0 {
        return city.plot;
    }
    // The specialized Warrior Monk purchase keeps its existing fallback checks.
    let ignore_enemy_occupation = warrior_monk
        && game
            .players
            .get(city.owner)
            .is_some_and(|owner| owner.kind != PlayerKind::Major);
    let map = truth_map(game);
    let preferred = stock_military_districts(game, city, definition.domain).filter(|district| {
        let status = stock_training_site(rules, city, &map, district.kind);
        status.pillaged == Check::No
            && status.contaminated == Check::No
            && (status.occupied == Check::No || ignore_enemy_occupation)
    });
    let occupied = |plot| stock_recruitment_formation_occupies(rules, game, plot, definition);
    let center_fallback = || match definition.domain {
        Domain::Sea => crate::geography::stock_coastal_land(game, city.plot),
        domain if warrior_monk => stock_recruitment_terrain(game, city.plot, domain),
        _ => true,
    };
    // Each eligible district may replace the tentative site or select the City Center.
    let mut site = city.plot;
    for district in preferred {
        site = if occupied(district.plot) && !occupied(city.plot) && center_fallback() {
            city.plot
        } else {
            district.plot
        };
    }
    site
}

pub(crate) struct UnitDeployment {
    pub(crate) plot: PlotId,
    pub(crate) air_base: Option<crate::air::Base>,
}

/// Deployment for grants and specialized acquisitions outside city recruitment.
pub(crate) fn truth_unit_deployment(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: &str,
) -> Option<UnitDeployment> {
    truth_deployment(rules, game, city, key, false)
}

pub(crate) fn truth_unit_recruitment(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: &str,
) -> Option<UnitDeployment> {
    if uses_stock_surface_recruitment(rules, key) {
        let plot = stock_recruitment_plot(rules, game, game.cities.get(city)?, key)?;
        return Some(UnitDeployment {
            plot,
            air_base: None,
        });
    }
    truth_deployment(rules, game, city, key, true)
}

fn truth_deployment(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: &str,
    recruitment: bool,
) -> Option<UnitDeployment> {
    let c = game.cities.get(city)?;
    let occupants = truth_deployment_occupants(rules, game);
    if rules
        .units
        .get(key)
        .is_some_and(|definition| definition.domain == Domain::Air)
    {
        return crate::air::recruitment_slots(
            rules,
            game,
            city,
            |base| crate::air::occupancy(game, base),
            None,
        )
        .find_map(|(base, plot)| {
            (air_deployment_slot(c.owner, plot, game.board.get(plot), &occupants) == Check::Yes)
                .then_some(UnitDeployment {
                    plot,
                    air_base: Some(base),
                })
        });
    }
    let map = truth_map(game);
    deployment_candidates(rules, c, key, &map, recruitment)
        .into_iter()
        .find(|plot| deployment_slot(rules, c, key, &map, &occupants, *plot) == Check::Yes)
        .map(|plot| UnitDeployment {
            plot,
            air_base: None,
        })
}

#[cfg(test)]
mod tests {
    use super::{
        player::{ConstructionCategory, ConstructionChoice, ConstructionMethod},
        *,
    };
    use crate::{
        action_space::{ActionSpace, Availability},
        engine::{Command, Currency, Simulator},
        model::{District, Governor},
        ordinary_content::PolicyEffect,
        player_view::PlayerView,
        production::QueueEdit,
        research::membership::Domains,
        resources::ResourceTypeNames,
        rules::{
            DecisionRules, compiled_buildings::BuildingNames, compiled_projects::ProjectNames,
            compiled_units::UnitTypeNames,
        },
        setup::{GameConfig, StartEra, new_game},
        visibility::refresh_visibility,
    };
    use std::sync::Arc;

    fn founded_city(rules: Ruleset) -> (Simulator, PlayerId, CityId) {
        let rules = Arc::new(rules);
        let game = new_game(&rules, GameConfig::default()).unwrap();
        let mut sim = Simulator::new(rules, game).unwrap();
        let actor = sim.game.active_player;
        let settler = sim
            .player_view()
            .unwrap()
            .owned_units()
            .find(|(_, unit)| unit.kind.as_str() == "settler")
            .unwrap()
            .0;
        sim.execute(
            actor,
            Command::FoundCity {
                settler,
                name: "Test City".into(),
            },
        )
        .unwrap();
        let city = sim.game.players.get(actor).unwrap().capital.unwrap();
        (sim, actor, city)
    }

    fn select(city: CityId, production: Production) -> Command {
        Command::SetProduction { city, production }
    }

    fn assert_known(view: &PlayerView<'_>, actions: &ActionSpace, command: &Command, known: bool) {
        assert_eq!(
            actions.availability(command),
            known.then_some(&Availability::Known),
            "{command:?}"
        );
        assert_eq!(view.allows(command).unwrap(), known, "{command:?}");
    }

    #[test]
    fn recruitment_facts_use_installed_definitions_for_foreign_unit_kinds() {
        let (sim, actor, city) = founded_city(Ruleset::stock());
        assert_ne!(sim.rules.units.keys().next().unwrap(), "galley");
        let foreign = Ruleset {
            units: ["galley", "missing_unit"]
                .into_iter()
                .map(|key| (key.into(), UnitDef::default()))
                .collect(),
            ..Ruleset::default()
        };
        let names = UnitTypeNames::new(&foreign);
        let galley = UnitOrder::new(names.kind("galley"), UnitFormation::Single);
        let fleet = UnitOrder::new("galley", UnitFormation::CorpsOrFleet);
        let unknown = UnitOrder::new(names.kind("missing_unit"), UnitFormation::CorpsOrFleet);
        let orders = [galley.clone(), fleet.clone(), unknown.clone()].map(Production::Unit);

        let quotes = crate::query::PurchaseQuotes::new(&sim.rules, &sim.game, actor);
        let facts = city_facts(&quotes, city, &orders).unwrap();
        assert_eq!(facts.unit_recruitment[&galley], Ok(()));
        assert_eq!(
            facts.unit_recruitment[&fleet],
            Err(RecruitmentDenial::from_static(
                "formation civic not unlocked"
            ))
        );
        assert_eq!(
            facts.unit_recruitment[&unknown],
            Err(RecruitmentDenial::from_static("unknown unit"))
        );
        assert!(facts.prices[&PurchaseItem::Unit(galley)].gold.is_some());
    }

    #[test]
    fn building_construction_checks_local_fallout_from_either_source_until_expiry() {
        for stock in [true, false] {
            let mut rules = Ruleset::stock();
            if !stock {
                rules.id = "authored-construction-fallout".into();
            }
            let (mut sim, _, city) = founded_city(rules);
            let center = sim.game.cities.get(city).unwrap().plot;
            let neighbor = sim.game.board.neighbors(center)[0];
            let turn = sim.game.turn;
            let check = |sim: &Simulator| {
                truth_can_construct_building(&sim.rules, &sim.game, city, "monument")
            };
            let denied = Err("building district is contaminated by fallout".to_owned());

            sim.game.systems.air.fallout.insert(neighbor, turn + 2);
            assert_eq!(check(&sim), Ok(()));
            sim.game.systems.air.fallout.insert(center, turn + 1);
            assert_eq!(check(&sim), denied);
            sim.game.systems.air.fallout.insert(center, turn);
            assert_eq!(check(&sim), Ok(()));

            sim.game
                .systems
                .environment
                .hazards
                .entry(center)
                .or_default()
                .fallout_until = turn + 1;
            assert_eq!(check(&sim), denied);
            sim.game.turn = turn + 1;
            assert_eq!(check(&sim), Ok(()));
        }
    }

    #[test]
    fn stock_dam_counts_inactive_coastal_border_and_duplicate_registrations() {
        use crate::hex::{OwnedRiverEdge, RiverFlow, RiverSide};

        let (mut sim, actor, _) = founded_city(Ruleset::stock());
        let site = PlotId(8);
        let coast_edge = OwnedRiverEdge {
            owner: PlotId(7),
            side: RiverSide::East,
        };
        let border_edge = OwnedRiverEdge {
            owner: site,
            side: RiverSide::East,
        };
        let first_on_edge = RiverId(4);
        let selected = RiverId(5);
        sim.game.systems.geography.river_names.clear();
        let board = &mut sim.game.board;
        *board = Board::new(3, 3, false, Plot::default());
        board.get_mut(site).unwrap().feature = Some(Feature::Floodplains);
        board.register_native_river_edge(coast_edge, RiverFlow::North, first_on_edge);
        board.register_native_river_edge(coast_edge, RiverFlow::North, selected);
        assert!(board.set_river_floodplains(selected, [site]));
        assert_eq!(board.river_id(coast_edge.owner, site), Some(first_on_edge));
        assert_eq!(border_edge.opposite(board), None);
        crate::geography::river_names::discover(&sim.rules, &mut sim.game, actor, vec![selected]);

        let board = &mut sim.game.board;
        board.get_mut(coast_edge.owner).unwrap().terrain = TileTerrain::Coast;
        board.clear_native_river_flags_at(coast_edge.owner);
        assert!(!board.is_river_crossing(coast_edge.owner, site));
        let dam = |game: &Game| truth_map(game).dam(&sim.rules, actor, site, false, &mut None);
        assert_eq!(
            dam(&sim.game),
            Err("Dam requires the same river on at least two sides".into())
        );

        let mut at_border = sim.game.clone();
        at_border
            .board
            .register_native_river_edge(border_edge, RiverFlow::South, selected);
        assert_eq!(dam(&at_border), Ok(false));

        let mut duplicate = sim.game.clone();
        duplicate
            .board
            .register_native_river_edge(coast_edge, RiverFlow::South, selected);
        duplicate
            .board
            .clear_native_river_flags_at(coast_edge.owner);
        assert_eq!(dam(&duplicate), Ok(false));
    }

    #[test]
    fn stock_dam_candidates_use_first_membership_and_hide_denial_details() {
        use crate::geography::river_names::{NamedRiver, discover};
        use crate::hex::{OwnedRiverEdge, RiverFlow, RiverSide};

        let (mut sim, actor, city) = founded_city(Ruleset::stock());
        let rival = sim
            .game
            .players
            .iter()
            .find_map(|(id, player)| {
                (id != actor && player.kind == PlayerKind::Major).then_some(id)
            })
            .unwrap();
        let c = sim.game.cities.get(city).unwrap();
        let center = c.plot;
        let site = c
            .territory
            .iter()
            .copied()
            .find(|&plot| plot != c.plot && is_passable_land(sim.game.board.get(plot).unwrap()))
            .unwrap();
        let geometry = sim.game.board.geometry();
        let hidden_edge = sim
            .game
            .board
            .ids()
            .find_map(|owner| {
                let edge = OwnedRiverEdge {
                    owner,
                    side: RiverSide::East,
                };
                let other = edge.opposite(&sim.game.board)?;
                (geometry.distance(site, owner)? > 3 && geometry.distance(site, other)? > 3)
                    .then_some(edge)
            })
            .unwrap();
        let local_edge = [RiverSide::East, RiverSide::Southeast, RiverSide::Southwest]
            .into_iter()
            .find_map(|side| {
                let edge = OwnedRiverEdge { owner: site, side };
                edge.opposite(&sim.game.board)
                    .filter(|&bank| bank != center)
                    .map(|_| edge)
            })
            .unwrap();
        let first = RiverId(9);
        let second = RiverId(3);
        let board = &mut sim.game.board;
        board.clear_rivers();
        let hidden_bank = hidden_edge.opposite(board).unwrap();
        let local_bank = local_edge.opposite(board).unwrap();
        for plot in [site, local_bank, hidden_edge.owner, hidden_bank] {
            board.get_mut(plot).unwrap().terrain = TileTerrain::Grassland;
        }
        board.get_mut(site).unwrap().feature = Some(Feature::Floodplains);
        board.register_native_river_edge(hidden_edge, RiverFlow::North, first);
        board.register_native_river_edge(local_edge, RiverFlow::North, second);
        board.register_native_river_edge(local_edge, RiverFlow::South, second);
        board.register_native_river_edge(local_edge, RiverFlow::South, first);
        assert!(board.set_river_floodplains(second, [site]));
        sim.game.systems.geography.river_names.clear();
        discover(&sim.rules, &mut sim.game, rival, vec![second]);
        let concealed = [local_bank, hidden_edge.owner, hidden_bank];
        let plots: BTreeMap<_, _> = sim
            .game
            .board
            .ids()
            .filter(|plot| !concealed.contains(plot))
            .map(|plot| (plot, sim.game.board.get(plot).unwrap().clone()))
            .collect();
        let player = sim.game.players.get_mut(actor).unwrap();
        player.technologies.insert("buttress".into());
        player.discovered = plots.keys().copied().collect();
        player.visible = player.discovered.clone().into();
        player.known_plots = plots.into();

        let item = Production::District {
            kind: DistrictKind::Dam,
            plot: site,
            layout: DistrictLayout::SinglePlot,
        };
        let selection = select(city, item.clone());
        let append = Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append { item: item.clone() },
        };
        let active = Production::Building("monument".into());
        sim.game.cities.get_mut(city).unwrap().production = Some(active.clone());
        let assert_admission = |sim: &Simulator, denial: Option<&str>| {
            let view = sim.player_view().unwrap();
            assert!(
                concealed
                    .iter()
                    .all(|&plot| view.known_plot(plot).is_none())
            );
            let actions = view.action_space().unwrap();
            for (method, command) in [
                (ConstructionMethod::Select, &selection),
                (ConstructionMethod::Append, &append),
            ] {
                let assessed = view.assess_construction(city, &item, method);
                let candidates = view
                    .construction_candidates(city, ConstructionCategory::Districts, method)
                    .unwrap();
                let advertised = candidates.iter().find(|(candidate, _)| candidate == &item);
                assert_known(&view, &actions, command, denial.is_none());
                if denial.is_some() {
                    assert_eq!(assessed, Err(DAM_SITE_UNAVAILABLE.into()));
                    assert!(advertised.is_none());
                    assert_eq!(
                        sim.validate(actor, command),
                        Err(crate::engine::Error::Invalid(DAM_SITE_UNAVAILABLE.into()))
                    );
                } else {
                    let choice = assessed.unwrap();
                    assert_eq!(choice.availability, Availability::Known);
                    assert_eq!(advertised, Some(&(item.clone(), choice)));
                    sim.validate(actor, command).unwrap();
                }
            }
            assert_eq!(
                crate::query::can_produce(&sim.rules, &sim.game, city, &item),
                denial.map_or(Ok(()), |reason| Err(reason.into()))
            );
        };
        assert_admission(&sim, None);

        assert!(sim.game.board.set_river_floodplains(second, [hidden_bank]));
        assert_admission(&sim, Some(DAM_WITHOUT_RIVER));
        assert!(sim.game.board.set_river_floodplains(second, [site]));

        assert!(sim.game.board.set_river_floodplains(first, [site]));
        for authored in [false, true] {
            if authored {
                sim.game.systems.geography.river_names.insert(
                    first,
                    NamedRiver {
                        name_key: "nile".into(),
                        stock_name_ordinal: None,
                        discoverer: rival,
                        banks: [hidden_edge.owner, hidden_bank].into(),
                    },
                );
            }
            assert_admission(&sim, Some(DAM_WITHOUT_RIVER_NAME));
        }

        sim.game.systems.geography.river_names.remove(&first);
        discover(&sim.rules, &mut sim.game, rival, vec![first]);
        assert_admission(&sim, Some(DAM_WITHOUT_TWO_RIVER_SIDES));
        assert!(sim.game.board.set_river_floodplains(first, [hidden_bank]));

        let rival_city = sim.game.cities.insert(City {
            owner: rival,
            ..City::default()
        });
        for bank in [local_bank, hidden_bank] {
            let district = sim.game.districts.insert(District {
                city: rival_city,
                plot: bank,
                kind: DistrictKind::Dam,
                ..District::default()
            });
            sim.game.board.get_mut(bank).unwrap().district = Some(district);
            assert_admission(&sim, None);
            assert!(sim.game.board.set_river_floodplains(second, [site, bank]));
            assert_admission(&sim, Some(DAM_BLOCKED_ON_RIVER));
            let rival_dam = sim.game.districts.get_mut(district).unwrap();
            rival_dam.pillaged = true;
            assert_admission(&sim, None);
            let rival_dam = sim.game.districts.get_mut(district).unwrap();
            rival_dam.pillaged = false;
            rival_dam.construction = ConstructionStatus::Placed;
            assert_admission(&sim, None);
            sim.game.board.get_mut(bank).unwrap().district = None;
            sim.game.districts.remove(district);
        }
        sim.game.cities.remove(rival_city);

        let mut fogged = sim.game.clone();
        fogged.players.get_mut(actor).unwrap().visible.remove(&site);
        let choice_in_fog = |game: &Game| {
            PlayerView::new(&sim.rules, game)
                .unwrap()
                .assess_construction(city, &item, ConstructionMethod::Select)
                .unwrap()
        };
        let fogged_choice = choice_in_fog(&fogged);
        assert!(matches!(
            fogged_choice.availability,
            Availability::Unconfirmed { .. }
        ));
        assert!(fogged.board.set_river_floodplains(first, [site]));
        assert_eq!(choice_in_fog(&fogged), fogged_choice);

        let mut blocked = Simulator {
            rules: Arc::clone(&sim.rules),
            game: sim.game.clone(),
        };
        assert!(blocked.game.board.set_river_floodplains(first, [site]));
        {
            let mut session = blocked.decision_session();
            for command in [&selection, &append] {
                assert_eq!(
                    session.execute(actor, command.clone()).unwrap_err(),
                    crate::engine::Error::Invalid(DAM_SITE_UNAVAILABLE.into())
                );
            }
            let state = session.game().cities.get(city).unwrap();
            assert_eq!(state.production.as_ref(), Some(&active));
            assert!(state.production_bank.queue.is_empty());
            assert!(session.game().board.get(site).unwrap().district.is_none());
        }

        let mut selected = Simulator {
            rules: Arc::clone(&sim.rules),
            game: sim.game.clone(),
        };
        selected
            .decision_session()
            .execute(actor, selection)
            .unwrap();
        assert_eq!(
            selected.game.cities.get(city).unwrap().production,
            Some(item.clone())
        );
        assert!(selected.game.board.get(site).unwrap().district.is_some());
        sim.decision_session().execute(actor, append).unwrap();
        let state = sim.game.cities.get(city).unwrap();
        assert_eq!(state.production, Some(active));
        assert_eq!(state.production_bank.queue, [item]);
        assert!(sim.game.board.get(site).unwrap().district.is_none());
    }

    #[test]
    fn managed_tile_clearing_candidates_and_commands_match_standalone() {
        use crate::congress::{ClearableFeature, Enactment, Resolution, Side, Target};

        const BONUS: &str = "test_bonus";
        const STRATEGIC: &str = "test_strategic";
        const HARVEST: &str = "test_harvest_without_definition";
        const REVEAL: &str = "test_reveal";
        const DISTRICT: DistrictKind = DistrictKind::Aerodrome;
        const WONDER: &str = "test_wonder";

        let mut rules = Ruleset::stock();
        rules.technologies.insert(
            REVEAL.into(),
            ResearchDef {
                cost: 100,
                ..Default::default()
            },
        );
        rules
            .technologies
            .insert(HARVEST.into(), rules.technologies[REVEAL].clone());
        let mut bonus = rules.resources["wheat"].clone();
        bonus.harvest.as_mut().unwrap().technology = HARVEST.into();
        rules.resources.insert(BONUS.into(), bonus);
        let mut strategic = rules.resources["iron"].clone();
        strategic.reveal_technology = Some(REVEAL.into());
        rules.resources.insert(STRATEGIC.into(), strategic);
        rules.districts.insert(
            DISTRICT,
            DistrictDef {
                cost: 500,
                ..Default::default()
            },
        );
        rules.wonders.insert(
            WONDER.into(),
            WonderDef {
                cost: 500,
                placement: vec![WonderPlacement::Land],
                ..Default::default()
            },
        );

        let (mut sim, actor, city) = founded_city(rules);
        // Edit after setup so the fixture represents a missing definition in an installed catalog.
        Arc::get_mut(&mut sim.rules)
            .unwrap()
            .technologies
            .remove(HARVEST);
        let c = sim.game.cities.get(city).unwrap();
        let site = c
            .territory
            .iter()
            .copied()
            .find(|&plot| {
                plot != c.plot && crate::geography::natural_wonder_at(&sim.game, plot).is_none()
            })
            .unwrap();
        let specs = [
            (
                ConstructionCategory::Districts,
                Production::District {
                    kind: DISTRICT,
                    plot: site,
                    layout: DistrictLayout::SinglePlot,
                },
            ),
            (
                ConstructionCategory::Wonders,
                Production::Wonder {
                    kind: WONDER.into(),
                    plot: site,
                    layout: WonderLayout::SinglePlot,
                },
            ),
        ];

        const FEATURE: &str =
            "feature removal technology missing or clearing banned by World Congress";
        const REGROW: &str = "wait for vegetation to regrow before construction";
        const DISTRICT_HARVEST: &str = "resource removal technology missing";
        const DISTRICT_PLOT: &str = "invalid district plot";
        const WONDER_RESOURCE: &str =
            "wonder resource cannot be removed or resource removal technology missing";
        const WONDER_PLOT: &str = "invalid wonder placement";

        #[derive(Clone, Copy, Debug)]
        struct Case {
            resource: Option<&'static str>,
            feature: Option<Feature>,
            technologies: &'static [&'static str],
            congress: bool,
            grant: bool,
            fogged: bool,
            unowned: bool,
            denials: [Option<&'static str>; 2],
        }
        let clear = Case {
            resource: None,
            feature: None,
            technologies: &[],
            congress: false,
            grant: false,
            fogged: false,
            unowned: false,
            denials: [None, None],
        };
        let woods = Case {
            resource: Some(BONUS),
            feature: Some(Feature::Woods),
            denials: [Some(FEATURE); 2],
            ..clear
        };
        let harvest = Case {
            technologies: &["mining", "irrigation", "bronze_working"],
            denials: [Some(DISTRICT_HARVEST), Some(WONDER_RESOURCE)],
            ..woods
        };
        let allowed = Case {
            technologies: &["mining", HARVEST],
            denials: [None, None],
            ..woods
        };
        let hidden = Case {
            resource: Some(STRATEGIC),
            // The original reveal requirement must have no effect.
            technologies: &["bronze_working"],
            ..clear
        };
        for case in [
            woods,
            harvest,
            allowed,
            Case {
                congress: true,
                denials: [Some(FEATURE); 2],
                ..allowed
            },
            Case {
                feature: Some(Feature::BurningWoods),
                congress: true,
                denials: [Some(REGROW); 2],
                ..allowed
            },
            Case {
                technologies: &[],
                fogged: true,
                ..woods
            },
            hidden,
            Case {
                grant: true,
                denials: [None, Some(WONDER_RESOURCE)],
                ..hidden
            },
            Case {
                technologies: &[REVEAL],
                denials: [Some(DISTRICT_PLOT), Some(WONDER_RESOURCE)],
                ..hidden
            },
            Case {
                resource: Some("uninstalled_deposit"),
                denials: [None, Some(WONDER_RESOURCE)],
                ..clear
            },
            Case {
                unowned: true,
                denials: [Some(DISTRICT_PLOT), Some(WONDER_PLOT)],
                ..allowed
            },
        ] {
            let mut game = sim.game.clone();
            *game.board.get_mut(site).unwrap() = Plot {
                feature: case.feature,
                resource: case.resource.map(ResourceKind::from),
                owner: (!case.unowned).then_some(actor),
                ..Default::default()
            };
            let player = game.players.get_mut(actor).unwrap();
            player.technologies.clear();
            player
                .technologies
                .extend(case.technologies.iter().copied().map(Key::from));
            if case.congress {
                game.systems.congress.active.push(Enactment {
                    resolution: Resolution::DeforestationTreaty,
                    side: Side::B,
                    target: Target::Feature(ClearableFeature::Woods),
                    expires: game.turn + 1,
                });
            }
            if case.grant {
                game.systems
                    .culture
                    .people_effects
                    .revealed_resources
                    .entry(actor)
                    .or_default()
                    .insert(STRATEGIC.into());
            }
            refresh_visibility(&sim.rules, &mut game);
            if case.fogged {
                game.players.get_mut(actor).unwrap().visible.remove(&site);
            }
            game.bind_resource_types(&sim.rules);

            for ((category, item), denial) in specs.iter().zip(case.denials) {
                let named = PlayerView::new(&sim.rules, &game).unwrap();
                let candidates = named
                    .construction_candidates(city, *category, ConstructionMethod::Select)
                    .unwrap();
                let assessment = named.assess_construction(city, item, ConstructionMethod::Select);
                if case.fogged {
                    assert!(matches!(
                        assessment,
                        Ok(ConstructionChoice {
                            availability: Availability::Unconfirmed { .. },
                            ..
                        })
                    ));
                } else {
                    assert_eq!(
                        assessment.as_ref().ok().map(|a| &a.availability),
                        denial.is_none().then_some(&Availability::Known),
                        "{item:?}, {case:?}"
                    );
                }

                let command = select(city, item.clone());
                let mut standalone = Simulator {
                    rules: Arc::clone(&sim.rules),
                    game: game.clone(),
                };
                let mut managed = Simulator {
                    rules: Arc::clone(&sim.rules),
                    game: game.clone(),
                };
                let mut session = managed.decision_session();
                let view = session.player_view().unwrap();
                assert_eq!(
                    view.construction_candidates(city, *category, ConstructionMethod::Select)
                        .unwrap(),
                    candidates,
                    "{case:?}"
                );
                assert_eq!(
                    view.assess_construction(city, item, ConstructionMethod::Select),
                    assessment,
                    "{case:?}"
                );
                let expected = standalone.execute(actor, command.clone());
                if case.fogged {
                    assert!(
                        matches!(&expected, Err(crate::engine::Error::Invalid(reason))
                        if reason.starts_with("construction placement unconfirmed:"))
                    );
                } else {
                    assert_eq!(
                        expected.as_ref().err(),
                        denial
                            .map(|reason| crate::engine::Error::Invalid(reason.into()))
                            .as_ref(),
                        "{item:?}, {case:?}"
                    );
                }
                let actual = session.execute(actor, command);
                assert_eq!(
                    serde_json::to_value(actual).unwrap(),
                    serde_json::to_value(expected).unwrap(),
                    "{case:?}"
                );
                drop(session);
                assert_eq!(
                    managed.snapshot_json().unwrap(),
                    standalone.snapshot_json().unwrap(),
                    "{case:?}"
                );
            }
        }
    }

    #[test]
    fn managed_building_construction_matches_named_and_foreign_inventories() {
        let mut rules = Ruleset::stock();
        let extension = "custom_monument_extension";
        rules.buildings.insert(
            extension.into(),
            BuildingDef {
                district: DistrictKind::CityCenter,
                cost: 6_000,
                prerequisite_building: Some("monument".into()),
                ..BuildingDef::default()
            },
        );
        let (sim, _, city) = founded_city(rules);
        let rules = &sim.rules;
        let district = sim.game.cities.get(city).unwrap().districts[0];
        let mut foreign_rules = (**rules).clone();
        foreign_rules
            .buildings
            .insert("aaa_foreign_building".into(), BuildingDef::default());

        let build = |key: &str| select(city, Production::Building(key.into()));
        let repair = select(
            city,
            Production::Repair(crate::tactics::RepairTarget::Building {
                district,
                building: "monument".into(),
            }),
        );
        for status in [
            None,
            Some(BuildingStatus::Intact),
            Some(BuildingStatus::Pillaged),
        ] {
            let mut named = sim.game.clone();
            named.unbind_building_types();
            if let Some(status) = status {
                let buildings = &mut named.districts.get_mut(district).unwrap().buildings;
                buildings.install("monument".into());
                buildings.set_pillaged("monument", status == BuildingStatus::Pillaged);
            }
            let snapshot = serde_json::to_vec(&named).unwrap();
            let mut bound = named.clone();
            let names = bound.bind_building_types(rules);
            let compiled = DecisionRules::new(
                rules,
                UnitTypeNames::new(rules),
                Domains::new(rules),
                ResourceTypeNames::new(rules),
                names,
                ProjectNames::new(rules),
                &bound.systems,
            );
            let mut foreign = named.clone();
            let foreign_names = foreign.bind_building_types(&foreign_rules);
            let catalog = ConstructionCatalog::new(&compiled);
            let foreign_extension = foreign_names.kind(foreign_names.resolve(extension).unwrap());
            assert_eq!(
                catalog
                    .building_definition(&foreign_extension)
                    .unwrap()
                    .cost,
                6_000
            );
            let foreign_only =
                foreign_names.kind(foreign_names.resolve("aaa_foreign_building").unwrap());
            assert!(catalog.building_definition(&foreign_only).is_none());
            let expected = PlayerView::new(rules, &named)
                .unwrap()
                .construction_candidates(
                    city,
                    ConstructionCategory::Buildings,
                    ConstructionMethod::Select,
                )
                .unwrap();
            for game in [&named, &bound, &foreign] {
                assert_eq!(serde_json::to_vec(game).unwrap(), snapshot);
                let view = PlayerView::new(rules, game)
                    .unwrap()
                    .with_decision_rules(&compiled);
                let actions = view.action_space().unwrap();
                assert_known(&view, &actions, &build("monument"), status.is_none());
                assert_known(
                    &view,
                    &actions,
                    &build(extension),
                    status == Some(BuildingStatus::Intact),
                );
                assert_known(
                    &view,
                    &actions,
                    &repair,
                    status == Some(BuildingStatus::Pillaged),
                );
                assert_eq!(
                    view.construction_candidates(
                        city,
                        ConstructionCategory::Buildings,
                        ConstructionMethod::Select
                    )
                    .unwrap(),
                    expected,
                );
            }
        }
    }

    #[test]
    fn building_orders_bind_on_commit_and_replay_from_string_snapshots() {
        let custom = "custom_workshop";
        let mut rules = Ruleset::stock();
        rules.buildings.insert(
            custom.into(),
            BuildingDef {
                district: DistrictKind::CityCenter,
                cost: 180,
                gold_cost: 710,
                ..BuildingDef::default()
            },
        );
        let (mut sim, actor, city) = founded_city(rules);
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .gold
            .set_cents(2_000);
        let names = Arc::clone(sim.game.systems.building_names.as_ref().unwrap());
        let assert_bound = |item: &Production, names: &Arc<BuildingNames>, key: &str| {
            let Production::Building(kind) = item else {
                panic!("expected building order");
            };
            assert_eq!(kind.as_str(), key);
            assert_eq!(kind.bound_id(names), Some(names.resolve(key).unwrap()));
        };
        let monument = Production::Building("monument".into());
        let workshop = Production::Building(custom.into());
        let append_monument = Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append {
                item: monument.clone(),
            },
        };
        let purchase = Command::Purchase {
            city,
            item: workshop.clone(),
            currency: Currency::Gold,
        };

        sim.execute(actor, select(city, monument.clone())).unwrap();
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .production_bank
            .credit(Some(&monument), 300)
            .unwrap();
        {
            let mut session = sim.decision_session();
            let offers = session
                .player_view()
                .unwrap()
                .construction_candidates(
                    city,
                    ConstructionCategory::Buildings,
                    ConstructionMethod::Select,
                )
                .unwrap();
            let offer = offers
                .into_iter()
                .find(|(item, _)| *item == workshop)
                .unwrap()
                .0;
            assert_bound(&offer, &names, custom);
            assert_eq!(
                serde_json::to_string(&offer).unwrap(),
                r#"{"Building":"custom_workshop"}"#
            );
            session.execute(actor, select(city, offer)).unwrap();
            session.execute(actor, append_monument.clone()).unwrap();
            let state = session.game().cities.get(city).unwrap();
            assert_bound(state.production.as_ref().unwrap(), &names, custom);
            assert_bound(&state.production_bank.queue[0], &names, "monument");
            assert_bound(
                &state.production_bank.investment(&monument).unwrap().item,
                &names,
                "monument",
            );
        }
        let active_cost =
            super::super::production_cost_in_city(&sim.rules, &sim.game, city, &workshop).unwrap();
        let gold_cost =
            super::super::purchase_cost(&sim.rules, &sim.game, actor, city, &workshop, false)
                .unwrap();
        let snapshot = sim.snapshot_json().unwrap();
        let mut restored =
            Simulator::from_snapshot_json(Arc::clone(&sim.rules), &snapshot).unwrap();
        assert_eq!(restored.snapshot_json().unwrap(), snapshot);
        let restored_names = restored.game.systems.building_names.as_ref().unwrap();
        let state = restored.game.cities.get(city).unwrap();
        assert_bound(state.production.as_ref().unwrap(), restored_names, custom);
        assert_bound(&state.production_bank.queue[0], restored_names, "monument");
        assert_bound(
            &state.production_bank.investment(&monument).unwrap().item,
            restored_names,
            "monument",
        );
        assert_eq!(
            super::super::production_cost_in_city(&restored.rules, &restored.game, city, &workshop),
            Some(active_cost)
        );
        sim.decision_session()
            .execute(actor, purchase.clone())
            .unwrap();
        restored.execute(actor, purchase).unwrap();
        assert_eq!(
            sim.snapshot_json().unwrap(),
            restored.snapshot_json().unwrap()
        );
        let state = sim.game.cities.get(city).unwrap();
        assert_eq!(state.production.as_ref(), Some(&monument));
        assert_eq!(state.production_bank.invested(&monument), 300);
        assert_eq!(
            sim.game.players.get(actor).unwrap().gold.cents(),
            2_000 - gold_cost
        );
        assert!(
            sim.game
                .districts
                .get(state.districts[0])
                .unwrap()
                .buildings
                .is_unpillaged(custom)
        );
    }

    #[test]
    fn managed_building_admission_matches_standalone_for_replacement_orders() {
        use crate::civilization::UniqueContent;
        use crate::engine::Error;

        let mut rules = Ruleset::stock();
        rules.id = "authored-building-admission".into();
        for key in [
            "required",
            "descendant",
            "sibling",
            "alternative",
            "candidate",
        ] {
            rules.buildings.insert(
                key.into(),
                BuildingDef {
                    district: DistrictKind::CityCenter,
                    cost: 60,
                    ..BuildingDef::default()
                },
            );
        }
        let mut owners = rules.civilizations.keys();
        let owner = owners.next().unwrap();
        let sibling_owner = owners.next().unwrap();
        for (key, base, civilization) in [
            ("required", "monument", owner),
            ("descendant", "required", owner),
            ("sibling", "monument", sibling_owner),
        ] {
            rules.unique_content.insert(
                key.into(),
                UniqueContent {
                    kind: ContentKind::Building,
                    civilization: Some(civilization.clone()),
                    leader: None,
                    constructible: true,
                    replaces: Some(base.into()),
                },
            );
        }
        let candidate = rules.buildings.get_mut("candidate").unwrap();
        candidate.prerequisite_building = Some("required".into());
        candidate.prerequisite_building_any = vec!["alternative".into()];
        candidate.mutually_exclusive_buildings = vec!["sibling".into()];
        let (sim, actor, city) = founded_city(rules);
        let district = sim.game.cities.get(city).unwrap().districts[0];
        let build = |key: &str| Production::Building(key.into());

        let primary = "prerequisite building missing";
        let alternative = "alternative prerequisite building missing";
        let excluded = "mutually exclusive building already present";
        for (installed, scheduled, item, queued, denial) in [
            (
                &[("descendant", false), ("alternative", false)][..],
                &[][..],
                "candidate",
                false,
                None,
            ),
            (
                &[("sibling", false), ("alternative", false)],
                &[],
                "candidate",
                false,
                Some(primary),
            ),
            (
                &[("descendant", true), ("sibling", false)],
                &[],
                "candidate",
                false,
                Some(primary),
            ),
            (
                &[("descendant", false), ("sibling", true)],
                &[],
                "candidate",
                false,
                Some(alternative),
            ),
            (
                &[
                    ("descendant", false),
                    ("alternative", false),
                    ("sibling", true),
                ],
                &[],
                "candidate",
                false,
                Some(excluded),
            ),
            (
                &[("sibling", true)],
                &[],
                "descendant",
                false,
                Some("building replacement family already present"),
            ),
            (&[], &["descendant", "alternative"], "candidate", true, None),
            (
                &[],
                &["descendant", "alternative", "sibling"],
                "candidate",
                true,
                Some(excluded),
            ),
        ] {
            let mut game = sim.game.clone();
            let inventory = &mut game.districts.get_mut(district).unwrap().buildings;
            for &(key, pillaged) in installed {
                inventory.install(key.into());
                inventory.set_pillaged(key, pillaged);
            }
            let state = game.cities.get_mut(city).unwrap();
            if let Some((active, pending)) = scheduled.split_first() {
                state.production = Some(build(active));
                for key in pending {
                    state.production_bank.queue.push(build(key));
                }
            }
            game.unbind_building_types();
            let mut standalone = Simulator {
                rules: Arc::clone(&sim.rules),
                game: game.clone(),
            };
            let mut managed = Simulator {
                rules: Arc::clone(&sim.rules),
                game,
            };
            let command = if queued {
                Command::EditProductionQueue {
                    city,
                    edit: QueueEdit::Append { item: build(item) },
                }
            } else {
                select(city, build(item))
            };
            let expected = standalone.execute(actor, command.clone());
            assert_eq!(
                expected.as_ref().err(),
                denial.map(|reason| Error::Invalid(reason.into())).as_ref(),
                "{command:?}, {installed:?}, {scheduled:?}",
            );
            let actual = managed.decision_session().execute(actor, command);
            assert_eq!(
                serde_json::to_value(actual).unwrap(),
                serde_json::to_value(expected).unwrap()
            );
            assert_eq!(
                managed.snapshot_json().unwrap(),
                standalone.snapshot_json().unwrap()
            );
        }
    }

    #[test]
    fn compiled_project_district_requirements_preserve_construction_admission() {
        use AcquisitionMethod::{Production as Continue, Queue, QueuePromotion, Selection};
        use ConstructionStatus::{Complete, Placed};

        let branch = DistrictKind::Aerodrome;
        let child = DistrictKind::Hippodrome;
        let sibling = DistrictKind::Neighborhood;
        // A stock district removed after founding plays the uninstalled requirement.
        let undefined = DistrictKind::Observatory;
        let matched = "branch_project";
        let missing = "missing_project";
        let unrestricted = "unrestricted_project";
        let mut rules = Ruleset::stock();
        rules.id = "authored-project-districts".into();
        for (key, replaces) in [
            (branch, DistrictKind::Campus),
            (child, branch),
            (sibling, DistrictKind::Campus),
        ] {
            rules
                .districts
                .insert(key, rules.districts[DistrictKind::Campus].clone());
            rules.unique_content.insert(
                key.as_str().into(),
                civilization::UniqueContent {
                    kind: ContentKind::District,
                    replaces: Some(replaces.as_str().into()),
                    constructible: true,
                    civilization: Some(if key == sibling { "germany" } else { "rome" }.into()),
                    leader: None,
                },
            );
        }
        for (key, district) in [
            (matched, Some(branch)),
            (missing, None),
            (unrestricted, None),
        ] {
            rules.projects.insert(
                key.into(),
                ProjectDef {
                    cost: 100,
                    district,
                    start_resource: (key == missing).then(|| ResourcePayment {
                        resource: "iron".into(),
                        amount: 1,
                    }),
                    ..Default::default()
                },
            );
        }
        let (mut sim, actor, city) = founded_city(rules);
        // Exercise a stale requirement in an independently authored catalog.
        let authored = Arc::make_mut(&mut sim.rules);
        authored.districts.remove(undefined);
        authored.projects.get_mut(missing).unwrap().district = Some(undefined);
        let rules = &sim.rules;
        let plot = sim
            .game
            .board
            .neighbors(sim.game.cities.get(city).unwrap().plot)[0];
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .remove(&plot);
        let district = sim.game.insert_district(District {
            city,
            plot,
            ..Default::default()
        });
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .districts
            .push(district);
        sim.game.board.get_mut(plot).unwrap().district = Some(district);
        let compiled = DecisionRules::new(
            rules,
            UnitTypeNames::new(rules),
            Domains::new(rules),
            ResourceTypeNames::new(rules),
            BuildingNames::new(rules),
            ProjectNames::new(rules),
            &sim.game.systems,
        );
        for (project, actual, status, pillaged, available) in [
            (matched, branch, Complete, false, [true; 4]),
            (matched, child, Complete, false, [true; 4]),
            (matched, sibling, Complete, false, [false; 4]),
            (matched, child, Complete, true, [false, false, true, true]),
            (matched, child, Placed, false, [false, true, false, false]),
            (matched, child, Placed, true, [false; 4]),
            (missing, undefined, Complete, false, [false; 4]),
            (unrestricted, undefined, Complete, false, [true; 4]),
        ] {
            let kind = actual;
            let state = sim.game.districts.get_mut(district).unwrap();
            state.kind = kind.clone();
            state.construction = status;
            state.pillaged = pillaged;
            sim.game.cities.get_mut(city).unwrap().production = Some(Production::District {
                kind,
                plot,
                layout: DistrictLayout::SinglePlot,
            });
            let catalog = ConstructionCatalog::new(&compiled);
            let item = Production::Project(project.into());
            for (method, allowed) in [Selection, Queue, QueuePromotion, Continue]
                .into_iter()
                .zip(available)
            {
                let expected = allowed
                    .then_some(())
                    .ok_or("project district missing".to_owned());
                for catalog in [None, Some(&catalog)] {
                    assert_eq!(
                        truth_acquisition_assessment(
                            rules, &sim.game, city, &item, method, catalog
                        )
                        .map(|_| ()),
                        expected,
                        "{project}, {actual}, {status:?}, pillaged {pillaged}",
                    );
                }
            }

            let standalone = PlayerView::new(rules, &sim.game).unwrap();
            let managed = PlayerView::new(rules, &sim.game)
                .unwrap()
                .with_decision_rules(&compiled);
            let command = select(city, item);
            for view in [standalone, managed] {
                assert_known(&view, &view.action_space().unwrap(), &command, available[0]);
            }
        }
    }

    #[test]
    fn production_options_preserve_local_orders_and_resource_unlocks() {
        let (mut sim, actor, city) = founded_city(Ruleset::stock());
        assert!(
            !sim.game
                .players
                .get(actor)
                .unwrap()
                .resources
                .contains_key("silk")
        );
        let c = sim.game.cities.get_mut(city).unwrap();
        c.production = Some(Production::Unit(UnitOrder::new(
            "swordsman",
            UnitFormation::CorpsOrFleet,
        )));
        c.production_bank.queue = vec![
            Production::Building("shipyard".into()),
            Production::Project("launch_moon_landing".into()),
        ]
        .into();
        sim.game.board.get_mut(c.plot).unwrap().resource = Some("silk".into());
        let rules = Arc::make_mut(&mut sim.rules);
        rules
            .units
            .get_mut("builder")
            .unwrap()
            .requirements
            .resource = Some("silk".into());
        rules.units.get_mut("scout").unwrap().requirements.resource = Some("silk".into());
        rules.units.get_mut("warrior").unwrap().upgrades_to = Some("scout".into());
        let builder = Production::Unit("builder".into());
        let queue = |edit| Command::EditProductionQueue { city, edit };
        {
            let view = sim.player_view().unwrap();
            let actions = view.action_space().unwrap();
            let edits = actions
                .representative_commands()
                .into_iter()
                .filter(|command| {
                    matches!(command, Command::EditProductionQueue { edit, .. } if
                    !matches!(edit, QueueEdit::Append { .. }))
                })
                .collect::<Vec<_>>();
            assert_eq!(
                edits,
                [
                    queue(QueueEdit::RemoveActive),
                    queue(QueueEdit::Remove { index: 0 }),
                    queue(QueueEdit::Move { from: 0, to: 1 }),
                    queue(QueueEdit::Remove { index: 1 }),
                    queue(QueueEdit::Move { from: 1, to: 0 }),
                ]
            );
            for command in edits {
                assert_known(&view, &actions, &command, true);
            }
        }

        sim.game.cities.get_mut(city).unwrap().production = None;
        let view = sim.player_view().unwrap();
        let actions = view.action_space().unwrap();
        assert_known(&view, &actions, &select(city, builder.clone()), true);
        assert_known(
            &view,
            &actions,
            &select(city, Production::Unit("warrior".into())),
            false,
        );

        sim.game.cities.get_mut(city).unwrap().production_bank.queue = vec![builder].into();
        let view = sim.player_view().unwrap();
        assert_known(
            &view,
            &view.action_space().unwrap(),
            &queue(QueueEdit::Retry),
            true,
        );
    }

    #[test]
    fn compiled_resource_prerequisites_preserve_ordered_custom_actions() {
        let (mut sim, actor, city) = founded_city(Ruleset::stock());
        let plot = sim.game.cities.get(city).unwrap().plot;
        let rules = Arc::make_mut(&mut sim.rules);
        rules.units.get_mut("scout").unwrap().requirements.resource = Some("silk".into());
        rules
            .buildings
            .get_mut("monument")
            .unwrap()
            .requirements
            .resource = Some("iron".into());
        let permit = "custom_permit";
        let project = "custom_resource_project";
        assert!(!rules.resources.contains_key(permit));
        rules.projects.insert(
            project.into(),
            crate::rules::ProjectDef {
                cost: 6_000,
                requirements: Requirements {
                    resource: Some(permit.into()),
                    ..Requirements::default()
                },
                ..crate::rules::ProjectDef::default()
            },
        );
        let resource_names = sim.game.bind_resource_types(rules);
        let compiled = DecisionRules::new(
            rules,
            UnitTypeNames::new(rules),
            Domains::new(rules),
            resource_names,
            BuildingNames::new(rules),
            ProjectNames::new(rules),
            &sim.game.systems,
        );
        let commands = [
            select(city, Production::Unit("scout".into())),
            select(city, Production::Building("monument".into())),
            select(city, Production::Project(project.into())),
        ];
        for (connected_silk, iron, custom_stock) in [
            (true, Some(1), Some(2)),
            (false, Some(0), Some(-1)),
            (true, Some(-1), Some(0)),
            (false, None, None),
        ] {
            let player = sim.game.players.get_mut(actor).unwrap();
            assert!(!player.resources.contains_key("silk"));
            for (key, stock) in [("iron", iron), (permit, custom_stock)] {
                if let Some(stock) = stock {
                    player.resources.insert(key.into(), stock);
                } else {
                    player.resources.remove(key);
                }
            }
            sim.game.board.get_mut(plot).unwrap().resource = connected_silk.then(|| "silk".into());

            let available = [
                connected_silk,
                iron.is_some_and(|stock| stock > 0),
                custom_stock.is_some_and(|stock| stock > 0),
            ];
            let expected: Vec<_> = commands
                .iter()
                .zip(available)
                .filter(|&(_, available)| available)
                .map(|(command, _)| command.clone())
                .collect();
            let view = PlayerView::new(rules, &sim.game).unwrap();
            for view in [
                view,
                PlayerView::new(rules, &sim.game)
                    .unwrap()
                    .with_decision_rules(&compiled),
            ] {
                let actions = view.action_space().unwrap();
                for (command, available) in commands.iter().zip(available) {
                    assert_known(&view, &actions, command, available);
                }
                let advertised = actions
                    .representative_commands()
                    .into_iter()
                    .filter(|command| commands.contains(command))
                    .collect::<Vec<_>>();
                assert_eq!(advertised, expected);
            }
        }
    }

    #[test]
    fn district_choices_preserve_placed_order_and_city_limits() {
        let (mut sim, actor, city) = founded_city(Ruleset::stock());
        let player = sim.game.players.get_mut(actor).unwrap();
        player.civilization = "rome".into();
        player.leader = "trajan".into();
        player
            .technologies
            .extend(["writing".into(), "currency".into()]);
        player.gold.set_cents(100_000);
        player.governors.push(Governor {
            kind: "reyna".into(),
            city: Some(city),
            promotions: ["contractor".into()].into(),
            ..Default::default()
        });
        let c = sim.game.cities.get_mut(city).unwrap();
        c.population = 4;
        c.governor = Some("reyna".into());
        let plots: Vec<_> = c
            .territory
            .iter()
            .copied()
            .filter(|&plot| plot != c.plot)
            .take(2)
            .collect();
        let [placed_plot, vacant_plot] = plots.try_into().unwrap();
        for plot in [placed_plot, vacant_plot] {
            *sim.game.board.get_mut(plot).unwrap() = Plot {
                owner: Some(actor),
                terrain: TileTerrain::Grassland,
                ..Default::default()
            };
        }
        let district = |cost| District {
            city,
            kind: DistrictKind::Campus,
            plot: placed_plot,
            construction: ConstructionStatus::Placed,
            construction_cost: cost,
            ..Default::default()
        };
        let first = sim.game.insert_district(district(7_000));
        let duplicate = sim.game.insert_district(district(8_000));
        // The command must choose the first site even with reversed membership order.
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .districts
            .extend([duplicate, first]);
        sim.game.board.get_mut(placed_plot).unwrap().district = Some(first);
        refresh_visibility(&sim.rules, &mut sim.game);

        let item = |kind: DistrictKind, plot| Production::District {
            kind,
            plot,
            layout: DistrictLayout::SinglePlot,
        };
        let placed = item(DistrictKind::Campus, placed_plot);
        let other_campus = item(DistrictKind::Campus, vacant_plot);
        let hub = item(DistrictKind::CommercialHub, vacant_plot);
        let select_method = ConstructionMethod::Select;
        let buy_method = ConstructionMethod::Purchase(Currency::Gold);
        let view = sim.player_view().unwrap();
        let choices = view
            .construction_candidates(city, ConstructionCategory::Districts, select_method)
            .unwrap();
        let campuses: Vec<_> = choices
            .into_iter()
            .filter_map(|(choice, _)| {
                matches!(&choice, Production::District { kind, .. } if *kind == DistrictKind::Campus)
                    .then_some(choice)
            })
            .collect();
        assert_eq!(campuses.as_slice(), std::slice::from_ref(&placed));
        assert_eq!(
            view.assess_construction(city, &other_campus, select_method)
                .unwrap_err(),
            "district already present"
        );
        assert_eq!(
            view.assess_construction(city, &hub, select_method)
                .unwrap_err(),
            "specialty district population limit"
        );
        let quote = view.assess_construction(city, &placed, buy_method).unwrap();
        let owner_cost =
            crate::district_pricing::cost(&sim.rules, &sim.game, city, DistrictKind::Campus, true)
                .unwrap();
        let expected_price = owner_cost * 4 / 500 * 500;
        assert_eq!(quote.purchase_cost, Some(expected_price));
        assert_eq!(quote.availability, Availability::Known);
        let truth = truth_purchase_assessment(&sim.rules, &sim.game, city, &placed, false, None)
            .unwrap()
            .district_purchase
            .unwrap();
        assert!(matches!(truth.site, DistrictPurchaseSite::Placed(id) if id == first));
        assert_eq!(truth.currency_cost, expected_price);

        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .districts
            .retain(|&id| id != duplicate);
        sim.game.districts.remove(duplicate).unwrap();
        let view = sim.player_view().unwrap();
        let actions = view.action_space().unwrap();
        assert_known(&view, &actions, &select(city, hub), true);
        assert_known(&view, &actions, &select(city, other_campus), false);
    }

    #[test]
    fn live_purchases_preserve_price_boundaries_and_currency_order() {
        use crate::{engine::Error, religion::FaithBalance};

        let mut rules = Ruleset::stock();
        rules
            .policies
            .get_mut("god_king")
            .unwrap()
            .effects
            .push(PolicyEffect::FaithCivilianPurchase);
        let (mut sim, actor, city) = founded_city(rules);
        let player = sim.game.players.get_mut(actor).unwrap();
        player.civics.insert("code_of_laws".into());
        player
            .policies
            .extend(["discipline".into(), "god_king".into()]);
        let item = Production::Unit("builder".into());
        let quote = |faith| {
            super::super::purchase_cost(&sim.rules, &sim.game, actor, city, &item, faith).unwrap()
        };
        let (gold_price, faith_price) = (quote(false), quote(true));
        assert_eq!(faith_price % 100, 0);
        let faith_at_price = faith_price / 100 * 256;
        let currencies = [Currency::Gold, Currency::Faith];
        for (gold, faith, expected) in [
            (gold_price - 1, faith_at_price - 1, [].as_slice()),
            (gold_price, faith_at_price - 1, &[Currency::Gold]),
            (gold_price - 1, faith_at_price, &[Currency::Faith]),
            (gold_price, faith_at_price + 1, &currencies),
        ] {
            let player = sim.game.players.get_mut(actor).unwrap();
            player.gold.set_cents(gold);
            player.faith = FaithBalance::from_raw_q8(faith);
            let view = sim.player_view().unwrap();
            let actions = view.action_space().unwrap();
            for (currency, price) in currencies.into_iter().zip([gold_price, faith_price]) {
                let command = Command::Purchase {
                    city,
                    item: item.clone(),
                    currency,
                };
                let affordable = expected.contains(&currency);
                assert_known(&view, &actions, &command, affordable);
                let assessment =
                    view.assess_construction(city, &item, ConstructionMethod::Purchase(currency));

                let mut execution = Simulator {
                    rules: Arc::clone(&sim.rules),
                    game: sim.game.clone(),
                };
                if affordable {
                    assert_eq!(assessment.unwrap().purchase_cost, Some(price));
                    execution.execute(actor, command).unwrap();
                    let player = execution.game.players.get(actor).unwrap();
                    match currency {
                        Currency::Gold => {
                            assert_eq!(player.gold.cents(), gold - price);
                            assert_eq!(player.faith, FaithBalance::from_raw_q8(faith));
                        }
                        Currency::Faith => {
                            assert_eq!(player.gold.cents(), gold);
                            assert_eq!(
                                player.faith,
                                FaithBalance::from_raw_q8(faith - faith_at_price)
                            );
                        }
                    }
                } else {
                    assert_eq!(assessment.unwrap_err(), "insufficient funds");
                    let before = execution.snapshot_json().unwrap();
                    assert_eq!(
                        execution.execute(actor, command).unwrap_err(),
                        Error::Invalid("insufficient currency".into())
                    );
                    assert_eq!(execution.snapshot_json().unwrap(), before);
                }
            }
            let construction = view.construction();
            let category = ConstructionCategory::Units;
            let offered = construction
                .city(city)
                .unwrap()
                .purchase_candidates(category, &construction.content_for_category(category))
                .into_iter()
                .filter_map(|(order, currency)| (order == item).then_some(currency))
                .collect::<Vec<_>>();
            assert_eq!(offered, expected);
        }
    }

    #[test]
    fn zero_price_still_requires_nonnegative_balance() {
        let (mut sim, actor, _) = founded_city(Ruleset::stock());
        let player = sim.game.players.get_mut(actor).unwrap();
        player.gold = crate::model::Treasury::from_stock_q8(-1);
        player.faith = crate::religion::FaithBalance::from_raw_q8(-1);
        for currency in [Currency::Gold, Currency::Faith] {
            assert!(!can_afford_purchase(player, currency, 0));
        }

        player.gold.set_cents(0);
        player.faith = 0.into();
        for currency in [Currency::Gold, Currency::Faith] {
            assert!(can_afford_purchase(player, currency, 0));
        }
    }

    #[test]
    fn district_quote_scales_after_existing_rates_and_preserves_legacy_terms() {
        for currency in [Currency::Gold, Currency::Faith] {
            let legacy = serde_json::json!({
                "currency": currency,
                "governor_percent": 73,
                "city_percent": 80,
            });
            let standard: DistrictPurchaseTerms = serde_json::from_value(legacy).unwrap();
            let multiplier = if currency == Currency::Gold { 4 } else { 2 };
            let existing = (10_001 * multiplier * 73 / 100) * 80 / 100;
            assert_eq!(
                standard.cost(10_001, currency, StartEra::Ancient),
                Some(existing)
            );
            for speed in [50, 67, 100, 150, 300] {
                let terms = DistrictPurchaseTerms {
                    speed_percent: speed,
                    ..standard
                };
                assert_eq!(
                    terms.cost(10_001, currency, StartEra::Ancient),
                    Some(existing * speed as i32 / 100)
                );
                assert_eq!(
                    DistrictPurchaseTerms {
                        city_percent: 0,
                        ..terms
                    }
                    .cost(10_001, currency, StartEra::Ancient),
                    Some(0)
                );
            }
            assert_eq!(
                DistrictPurchaseTerms {
                    speed_percent: 300,
                    city_percent: i32::MAX,
                    ..standard
                }
                .cost(i32::MAX, currency, StartEra::Ancient),
                Some(i32::MAX)
            );
        }
    }
}
