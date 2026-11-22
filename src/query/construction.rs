//! Construction predicates shared by execution and observation-only choices.
use super::*;
use crate::action_space::{ActionFamily, Availability, Family};
use crate::civilization::ContentAccess;
use crate::engine::{Command, Currency, Obligation};
use crate::environment::{
    HazardMetadata, RiverEdge, RiverNetwork, edges_sharing_river_vertex, flood_at, floodplain,
};
use crate::geography::ContinentId;
use crate::hex::{Board, HexGeometry};
use crate::model::Terrain as TileTerrain;
use crate::ordinary_content::WonderPlacement;
use crate::production::ConstructionStatus;
use crate::rules::{
    ProjectDef,
    compiled_buildings::IndexedBuilding,
    compiled_construction::ConstructionCatalog,
    compiled_districts::{CompiledDistricts, DistrictTypeId},
};
use crate::space_race::{ExpeditionDestination, SpaceProject, expedition_destination};
use crate::unit_economy::{self, ResourcePayment};
use crate::visibility::Observation;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

pub(crate) mod player;

const DAM_RIVER_UNCONFIRMED: &str = "Dam river availability depends on unexplored or fogged banks";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PurchaseItem {
    Unit(UnitOrder),
    Building(Key),
    District(Key),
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
        // Legacy imported facts omit speed, matching the saved game's Standard
        // zero encoding. Placement/history costs remain independent of this quote.
        let speed = if self.speed_percent == 0 {
            100
        } else {
            self.speed_percent
        };
        Some((city_cost * i64::from(speed) / 100).clamp(0, i64::from(i32::MAX)) as i32)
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
    Some(DistrictPurchaseTerms {
        currency,
        speed_percent: crate::environment::speed_percent(game),
        governor_percent: crate::diplomacy::district_purchase_cost_percent(game, city),
        city_percent: (crate::civilization::complete::city_purchase_percent(game, city)
            - crate::government::purchase_discount(
                rules,
                game,
                game.cities.get(city)?.owner,
                currency == Currency::Faith,
            ))
        .max(0),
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
        None => crate::district_pricing::cost(rules, game, city, kind, true)?,
    };
    district_purchase_terms(rules, game, city)?.cost(price, currency, game.world.start_era)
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
    #[serde(with = "recruitment_entries")]
    pub unit_recruitment: BTreeMap<UnitOrder, Result<(), RecruitmentDenial>>,
    pub building_restrictions: BTreeMap<Key, Result<(), String>>,
    pub project_restrictions: BTreeMap<ProjectKind, Result<(), String>>,
    #[serde(with = "price_entries")]
    pub prices: BTreeMap<PurchaseItem, PurchasePrices>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub district_purchase: Option<DistrictPurchaseTerms>,
    /// Own operational Aerodrome and City Center plots with free recruitment slots.
    pub air_deployment_plots: BTreeSet<PlotId>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ConstructionFacts {
    #[serde(default, skip_serializing_if = "crate::setup::StartEra::is_ancient")]
    pub start_era: crate::setup::StartEra,
    #[serde(default)]
    pub district_pricing: Option<crate::district_pricing::Context>,
    /// Owner-wide acquisition fact; absent imported context fails closed.
    #[serde(default)]
    pub trader_capacity_available: Option<bool>,
    pub cities: BTreeMap<CityId, CityConstructionFacts>,
    pub protected_plots: BTreeSet<PlotId>,
    /// Owned and currently visible physical reservations, including inactive orders.
    #[serde(default)]
    pub wonder_sites: BTreeMap<PlotId, crate::model::WonderSite>,
    #[serde(default)]
    pub own_wonders_in_progress: BTreeMap<Key, CityId>,
    #[serde(default)]
    pub revealed_resources: BTreeSet<Key>,
    /// Public completion claim keys, without builder identities or locations.
    pub completed_wonders: BTreeSet<Key>,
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
    air_training: impl FnOnce() -> Result<(), &'static str>,
) -> Result<(), RecruitmentDenial> {
    let deny = RecruitmentDenial::from_static;
    let c = game.cities.get(city).ok_or_else(|| deny("unknown city"))?;
    let owner = c.owner;
    let required = rules
        .units
        .get(kind)
        .and_then(|d| d.required_local_building.as_deref());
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
    if rules
        .units
        .get(kind)
        .is_some_and(|d| d.domain == Domain::Air)
    {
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
    Only(Currency),
    Neither,
}
impl QuoteCurrencies {
    fn includes(self, currency: Currency) -> bool {
        match self {
            Self::Both => true,
            Self::Only(requested) => requested == currency,
            Self::Neither => false,
        }
    }
}

fn city_facts<'a>(
    quotes: &super::PurchaseQuotes<'_>,
    city: CityId,
    items: impl IntoIterator<Item = &'a Production>,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> Option<CityConstructionFacts> {
    quotes.game.cities.get(city)?;
    let city_quotes = quotes.for_city(city);
    Some(city_order_facts(
        quotes,
        city,
        city_quotes.as_ref(),
        items,
        catalog,
        QuoteCurrencies::Both,
        OrderChecks {
            air_training: || crate::air::check_training(quotes.rules, quotes.game, city),
            has_lowlands: || crate::environment::coastal_lowland_count(quotes.game, city) > 0,
            has_river: |plot| quotes.game.board.get(plot).is_some_and(|p| p.river),
            power_project_available: |key: &str| {
                crate::environment::project_allowed(quotes.game, city, key)
            },
        },
    ))
}

struct OrderChecks<A, L, R, P> {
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
    let mut last_unit_gate = None::<(&str, Result<(), RecruitmentDenial>)>;
    let mut has_units = false;
    let mut unit_terms = None;
    let air_training = OnceCell::new();
    let wall_upgrade = OnceCell::new();
    // The city requirements for eligible formations depend only on domain and rank.
    let formation_gates = [const { [const { OnceCell::new() }; 2] }; 2];
    for item in items {
        match item {
            Production::Unit(k) => {
                has_units = true;
                let kind = k.as_str();
                let gate = match last_unit_gate {
                    Some((previous, ref gate)) if previous == kind => gate,
                    _ => {
                        unit_terms = None;
                        &last_unit_gate
                            .insert((
                                kind,
                                unit_gate(rules, game, city, kind, || {
                                    *air_training.get_or_init(&checks.air_training)
                                }),
                            ))
                            .1
                    }
                };
                let recruitment = gate.clone().and_then(|()| {
                    crate::formation_production::gate_with_city(rules, k, |domain| {
                        let naval = usize::from(domain == Domain::Sea);
                        let rank = usize::from(k.formation == UnitFormation::ArmyOrArmada);
                        *formation_gates[naval][rank].get_or_init(|| {
                            crate::formation_production::city_gate(
                                rules,
                                game,
                                city,
                                domain,
                                k.formation,
                            )
                        })
                    })
                    .map_err(RecruitmentDenial::from_static)
                });
                if recruitment.is_ok() && (gold_requested || faith_requested) {
                    let [gold, faith] = unit_terms.get_or_insert_with(|| {
                        city_quotes.as_ref().map_or([None, None], |quotes| {
                            let unit = rules.units.get(kind);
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
                    prices.push((
                        PurchaseItem::Unit(k.clone()),
                        PurchasePrices {
                            gold: gold.as_ref().map(|terms| terms.cost(k, quotes.speed)),
                            faith: faith.as_ref().map(|terms| terms.cost(k, quotes.speed)),
                        },
                    ));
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
                    prices.push((
                        PurchaseItem::Building(k.clone()),
                        PurchasePrices {
                            gold: city_quotes
                                .filter(|_| gold_requested)
                                .and_then(|quotes| quotes.cost(item, false)),
                            faith: city_quotes
                                .filter(|_| faith_requested)
                                .and_then(|quotes| quotes.cost(item, true)),
                        },
                    ));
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
    CityConstructionFacts {
        resource_retained_percent: (has_units || matches!(currencies, QuoteCurrencies::Both))
            .then(|| unit_economy::adapter::acquisition_retained_percent(game, city)),
        has_military_academy: (has_units || matches!(currencies, QuoteCurrencies::Both))
            && city_quotes.is_some_and(super::CityPurchaseQuotes::has_military_academy),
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
    player: &Player,
    preserve_feature: bool,
    facts: &ConstructionFacts,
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
                    (crate::feature_removal::definition(feature).is_none()
                        || crate::feature_removal::assess(player, feature).is_ok())
                        && !facts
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

fn placement_facts(game: &Game, actor: PlayerId) -> ConstructionFacts {
    ConstructionFacts {
        start_era: game.world.start_era,
        wonder_sites: observe_wonder_sites(game, actor),
        own_wonders_in_progress: game
            .world
            .wonder_sites
            .values()
            .filter(|site| {
                site.status == ConstructionStatus::Placed
                    && game.cities.get(site.city).is_some_and(|c| c.owner == actor)
            })
            .map(|site| (site.kind.clone(), site.city))
            .collect(),
        revealed_resources: game
            .systems
            .culture
            .people_effects
            .revealed_resources
            .get(&actor)
            .cloned()
            .unwrap_or_default(),
        completed_wonders: game
            .systems
            .ordinary_content
            .completed_wonder_grants
            .iter()
            .chain(game.world.wonders.keys())
            .cloned()
            .collect(),
        completed_wonders_known: true,
        protected_features: crate::congress::ClearableFeature::ALL
            .into_iter()
            .filter(|feature| !crate::congress::feature_clear_allowed(game, feature.feature()))
            .collect(),
        original_capital_continent: crate::geography::original_capital_continent(game, actor),
        ..Default::default()
    }
}

/// Projects only own restrictions/prices and globally public wonder completion claims.
/// This never calls can_produce/can_purchase or validates a spatial target.
pub fn observe_facts(rules: &Ruleset, game: &Game, actor: PlayerId) -> ConstructionFacts {
    let air_access = crate::air::BaseAccessIndex::new(rules, game, actor);
    observe_facts_with_air_access(rules, game, actor, &air_access)
}

pub(crate) fn observe_facts_with_air_access(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    air_access: &crate::air::BaseAccessIndex<'_>,
) -> ConstructionFacts {
    observe_catalog_facts(rules, game, actor, air_access, None, None)
}

pub(crate) fn observe_decision_facts(
    rules: &Ruleset,
    game: &Game,
    air_access: &crate::air::BaseAccessIndex<'_>,
    observation: &Observation,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> ConstructionFacts {
    let content = if catalog.is_some() {
        ContentAccess::new(rules, &observation.player)
    } else {
        ContentAccess::indexed(rules, &observation.player)
    };
    observe_catalog_facts(
        rules,
        game,
        observation.player_id,
        air_access,
        Some(&content),
        catalog,
    )
}

enum CatalogDefinition<'a, 'r> {
    Unit {
        definition: &'r UnitDef,
        successors: OnceCell<Vec<UnitOrder>>,
    },
    Building(IndexedBuilding<'a, 'r>),
    Project(&'r ProjectDef),
    Other,
}

/// Owner-wide prerequisites for the ordinary nonspatial choices. Full
/// observations also disclose city restrictions and prices for locked content.
fn non_spatial_catalog<'a, 'b>(
    rules: &'a Ruleset,
    content: Option<&'b ContentAccess<'a>>,
    catalog: Option<&'b ConstructionCatalog<'_, 'a>>,
    category: Option<player::ConstructionCategory>,
) -> impl Iterator<Item = (Production, CatalogDefinition<'b, 'a>)> + 'b
where
    'a: 'b,
{
    let prerequisites_met = move |requirements| {
        content.is_none_or(|content| super::requirements_met(content.player, requirements))
    };
    let compiled = catalog
        .zip(content)
        .map(|(catalog, content)| (catalog, content.player));
    let units = category.is_none_or(|kind| kind == player::ConstructionCategory::Units);
    let buildings = category.is_none_or(|kind| kind == player::ConstructionCategory::Buildings);
    let projects = category.is_none_or(|kind| kind == player::ConstructionCategory::Projects);
    let authored_units = (compiled.is_none() && units).then(|| {
        rules.units.iter().filter_map(move |(key, def)| {
            content
                .is_none_or(|content| {
                    unit_economy::can_recruit_definition(
                        || unit_economy::unlocked(content.player, def),
                        || unit_economy::hard_obsolete(content.player, def),
                        || {
                            def.requirements
                                .resource
                                .as_deref()
                                .is_none_or(|key| super::has_resource(content.player, key))
                        },
                        || content.available(ContentKind::Unit, key),
                    )
                })
                .then_some((key.as_str(), def))
        })
    });
    let authored_buildings = (compiled.is_none() && buildings).then(|| {
        rules.buildings.iter().filter_map(move |(key, def)| {
            prerequisites_met(&def.requirements).then_some(key.as_str())
        })
    });
    let authored_projects = (compiled.is_none() && projects).then(|| {
        rules.projects.iter().filter_map(move |(key, def)| {
            prerequisites_met(&def.requirements).then_some(key.as_str())
        })
    });
    authored_units
        .into_iter()
        .flatten()
        .flat_map(|(key, def)| {
            crate::formation_production::orders(key).map(move |order| {
                (
                    Production::Unit(order),
                    CatalogDefinition::Unit {
                        definition: def,
                        successors: OnceCell::new(),
                    },
                )
            })
        })
        .chain(
            compiled
                .into_iter()
                .filter(move |_| units)
                .flat_map(|(catalog, player)| catalog.eligible_units(player))
                .flat_map(|(kind, def)| {
                    crate::formation_production::orders(kind).map(move |order| {
                        (
                            Production::Unit(order),
                            CatalogDefinition::Unit {
                                definition: def,
                                successors: OnceCell::new(),
                            },
                        )
                    })
                }),
        )
        .chain(
            authored_buildings
                .into_iter()
                .flatten()
                .map(|key| (Production::Building(key.into()), CatalogDefinition::Other)),
        )
        .chain(
            compiled
                .into_iter()
                .filter(move |_| buildings)
                .flat_map(|(catalog, player)| catalog.eligible_buildings(player))
                .map(|building| {
                    (
                        Production::Building(building.key().into()),
                        CatalogDefinition::Building(building),
                    )
                }),
        )
        .chain(
            authored_projects
                .into_iter()
                .flatten()
                .map(|key| (Production::Project(key.into()), CatalogDefinition::Other)),
        )
        .chain(
            compiled
                .into_iter()
                .filter(move |_| projects)
                .flat_map(|(catalog, player)| catalog.eligible_projects(player))
                .map(|(kind, definition)| {
                    (
                        Production::Project(kind),
                        CatalogDefinition::Project(definition),
                    )
                }),
        )
}

fn observe_catalog_facts(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    air_access: &crate::air::BaseAccessIndex<'_>,
    content: Option<&ContentAccess<'_>>,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> ConstructionFacts {
    let mut facts = placement_facts(game, actor);
    facts.district_pricing = crate::district_pricing::context(rules, game, actor);
    // All ordinary unit choices share this one owner-wide fact, independent of city count.
    if rules.units.values().any(|def| def.can_trade) {
        facts.trader_capacity_available = Some(
            super::owned_trader_count(rules, game, actor)
                < super::trade_capacity(rules, game, actor),
        );
    }
    let mut occupied = BTreeMap::new();
    for aircraft in game.systems.air.aircraft.values() {
        *occupied.entry(aircraft.base).or_insert(0) += 1;
    }
    let quotes = super::PurchaseQuotes::new(rules, game, actor);
    let items = OnceCell::new();
    for (id, c) in game.cities.iter().filter(|(_, c)| c.owner == actor) {
        let items = items.get_or_init(|| {
            non_spatial_catalog(rules, content, catalog, None)
                .map(|(item, _)| item)
                .collect::<Vec<_>>()
        });
        // Swap and retry inspect existing city commitments directly, even
        // when the owner-wide catalog excludes them.
        let existing_orders = content
            .into_iter()
            .flat_map(|_| c.production.iter().chain(&c.production_bank.queue))
            .filter(|item| {
                let known = match item {
                    Production::Unit(order) => rules.units.contains_key(order.as_str()),
                    Production::Building(key) => rules.buildings.contains_key(key),
                    Production::Project(key) => project_definition(rules, catalog, key).is_some(),
                    _ => false,
                };
                known && !items.contains(item)
            });
        if let Some(mut city) =
            city_facts(&quotes, id, items.iter().chain(existing_orders), catalog)
        {
            city.district_purchase = district_purchase_terms(rules, game, id);
            city.air_deployment_plots = crate::air::recruitment_slots(
                rules,
                game,
                id,
                |base| occupied.get(&base).copied().unwrap_or(0),
                Some(air_access),
            )
            .map(|(_, plot)| plot)
            .collect();
            facts.cities.insert(id, city);
        }
        facts.protected_plots.extend(
            c.territory
                .iter()
                .copied()
                .filter(|p| crate::culture::protected_plot(game, *p)),
        );
    }
    facts.blocked_production = crate::congress::blocked_buildings(rules, game)
        .cloned()
        .map(PurchaseItem::Building)
        .collect();
    facts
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
    kind: &'a str,
    installed_kind: Option<DistrictTypeId>,
    pillaged: bool,
    buildings: Option<&'a BuildingInventory>,
    plot: PlotId,
}
impl<'a> DistrictFacts<'a> {
    fn from_district(d: &'a District, owned: bool) -> Self {
        Self::from_installed(d, owned, None)
    }

    fn from_installed(
        d: &'a District,
        owned: bool,
        districts: Option<&CompiledDistricts<'_>>,
    ) -> Self {
        Self {
            layout: &d.layout,
            construction: d.construction,
            construction_cost: owned.then_some(d.construction_cost),
            city: d.city,
            kind: d.kind.as_str(),
            installed_kind: districts.and_then(|districts| districts.id_for(&d.kind)),
            pillaged: d.pillaged,
            buildings: owned.then_some(&d.buildings),
            plot: d.plot,
        }
    }
}
enum CoastalFlood<'a> {
    Game(&'a Game),
    Observed(Option<&'a BTreeMap<PlotId, HazardMetadata>>),
}
struct PlacementMap<'a> {
    geometry: HexGeometry,
    tiles: Tiles<'a>,
    districts: BTreeMap<DistrictId, DistrictFacts<'a>>,
    natural_wonders: BTreeSet<PlotId>,
    continents: &'a BTreeMap<PlotId, ContinentId>,
    contaminated: BTreeSet<PlotId>,
    coastal_flood: CoastalFlood<'a>,
    river_edges: Cow<'a, BTreeSet<RiverEdge>>,
    rivers: OnceCell<RiverNetwork>,
}
impl<'a> PlacementMap<'a> {
    fn tile(&self, id: PlotId) -> Option<&Plot> {
        match self.tiles {
            Tiles::Truth(board) => board.get(id),
            Tiles::Known { plots, visible, .. } => {
                visible.contains(&id).then(|| plots.get(&id)).flatten()
            }
        }
    }
    fn coastal_flooded(&self, id: PlotId) -> Option<bool> {
        self.tile(id)?;
        match self.coastal_flood {
            CoastalFlood::Game(game) => Some(flood_at(game, id)),
            CoastalFlood::Observed(hazards) => Some(
                hazards?
                    .get(&id)
                    .is_some_and(HazardMetadata::coastal_flooded),
            ),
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
        Check::from(self.river_edges.contains(&(a.min(b), a.max(b))))
    }
    fn dam(
        &self,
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
        let network = self
            .rivers
            .get_or_init(|| RiverNetwork::new(self.geometry, &self.river_edges));
        let river = network.river_at(plot);
        let incomplete_topology = |site| {
            let Tiles::Known { plots, .. } = self.tiles else {
                return false;
            };
            let undiscovered = |plot| !plots.contains_key(&plot);
            if undiscovered(site) || self.geometry.neighbors(site).into_iter().any(undiscovered) {
                return true;
            }
            network.rivers_at(site).any(|id| {
                network.river(id).edges.iter().any(|&edge| {
                    edges_sharing_river_vertex(self.geometry, edge)
                        .any(|(a, b)| undiscovered(a) || undiscovered(b))
                })
            })
        };
        let incomplete = incomplete_topology(plot);
        if !placed && river.is_none_or(|(_, sides)| sides < 2) {
            let potentially_two_sides = matches!(self.tiles, Tiles::Known { plots, .. } if {
                self.geometry.neighbors(plot).into_iter().filter(|&other| {
                    !plots.contains_key(&other)
                        || self.river_edges.contains(&(plot.min(other), plot.max(other)))
                }).take(2).count() == 2
            });
            if !incomplete || !potentially_two_sides {
                return Err("Dam requires the same river on at least two sides".into());
            }
            uncertain.get_or_insert("Dam river sides unconfirmed".into());
        }
        if let Some((river, _)) = river {
            for dam in self.districts.values().filter(|d| {
                d.kind == "dam" && d.construction == ConstructionStatus::Complete && d.plot != plot
            }) {
                if !incomplete
                    && !incomplete_topology(dam.plot)
                    && network
                        .river_at(dam.plot)
                        .is_some_and(|(id, _)| id == river)
                {
                    return Err("Dam placement unavailable on this river".into());
                }
            }
        }
        // Charted edges can establish local geometry while a bank in fog may
        // still contain a Dam. Authoritative admission checks that reservation.
        Ok(incomplete
            || matches!(self.tiles, Tiles::Known { .. })
                && river.is_some_and(|(id, _)| {
                    network
                        .river(id)
                        .banks
                        .iter()
                        .any(|&bank| self.tile(bank).is_none())
                }))
    }
    fn any(
        &self,
        ids: impl IntoIterator<Item = PlotId>,
        mut predicate: impl FnMut(PlotId) -> Check,
    ) -> Check {
        ids.into_iter()
            .fold(Check::No, |result, id| result.or(predicate(id)))
    }
    fn lake(&self, plot: PlotId) -> Check {
        match self.check(plot, |p| p.terrain == TileTerrain::Coast) {
            Check::No => return Check::No,
            Check::Unknown => return Check::Unknown,
            Check::Yes => {}
        }
        let mut seen = BTreeSet::from([plot]);
        let mut pending = vec![plot];
        let mut unknown = false;
        while let Some(at) = pending.pop() {
            for next in self.geometry.neighbors(at) {
                let Some(tile) = self.tile(next) else {
                    unknown = true;
                    continue;
                };
                if tile.terrain == TileTerrain::Ocean {
                    return Check::No;
                }
                if tile.terrain == TileTerrain::Coast && seen.insert(next) {
                    if seen.len() > 9 {
                        return Check::No;
                    }
                    pending.push(next);
                }
            }
        }
        if unknown { Check::Unknown } else { Check::Yes }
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
                d.kind,
                kind,
            ))
        }
    }
}
fn active_fallout(game: &Game) -> impl Iterator<Item = PlotId> {
    game.systems
        .air
        .fallout
        .iter()
        .filter(|(_, until)| **until > game.turn)
        .map(|(id, _)| *id)
        .chain(
            game.systems
                .environment
                .hazards
                .iter()
                .filter(|(_, h)| h.fallout_until > game.turn)
                .map(|(id, _)| *id),
        )
}

fn truth_map(game: &Game) -> PlacementMap<'_> {
    PlacementMap {
        geometry: game.board.geometry(),
        tiles: Tiles::Truth(&game.board),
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
        contaminated: active_fallout(game).collect(),
        coastal_flood: CoastalFlood::Game(game),
        river_edges: Cow::Borrowed(&game.board.river_edges),
        rivers: OnceCell::new(),
    }
}
fn observed_map<'a>(
    o: &'a Observation,
    catalog: Option<&CompiledDistricts<'_>>,
) -> Option<PlacementMap<'a>> {
    let mut districts: BTreeMap<_, _> = o
        .owned_districts
        .iter()
        .map(|(id, d)| (*id, DistrictFacts::from_installed(d, true, catalog)))
        .collect();
    if let Some(tactics) = &o.domains.tactics {
        for (id, d) in &tactics.visible_districts {
            districts.entry(*id).or_insert(DistrictFacts {
                layout: &d.layout,
                construction: d.construction,
                construction_cost: None,
                city: d.city,
                kind: &d.kind,
                installed_kind: catalog.and_then(|catalog| catalog.resolve(&d.kind)),
                pillaged: d.pillaged,
                buildings: None,
                plot: d.plot,
            });
        }
    }
    let mut contaminated: BTreeSet<_> = o
        .air
        .fallout
        .iter()
        .filter(|(_, until)| **until > o.turn)
        .map(|(id, _)| *id)
        .collect();
    if let Some(e) = &o.domains.environment {
        contaminated.extend(
            e.known_hazards
                .iter()
                .filter(|(_, h)| h.fallout_until > o.turn)
                .map(|(id, _)| *id),
        );
    }
    Some(PlacementMap {
        geometry: HexGeometry::new(o.width, o.height, o.wrap_x)?,
        tiles: Tiles::Known {
            plots: &o.known_tiles,
            visible: &o.visible,
            discovered: &o.player.discovered,
        },
        districts,
        natural_wonders: o
            .geography
            .wonders
            .values()
            .flat_map(|w| w.tiles.iter().copied())
            .collect(),
        continents: &o.geography.continents,
        contaminated,
        coastal_flood: CoastalFlood::Observed(
            o.domains.environment.as_ref().map(|e| &e.known_hazards),
        ),
        river_edges: Cow::Borrowed(&o.known_river_edges),
        rivers: OnceCell::new(),
    })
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
        if crate::ordinary_content::diplomatic_quarter_district(rules, kind))
    {
        for id in player
            .cities
            .iter()
            .filter(|&&other| other != city)
            .filter_map(|&other| game.cities.get(other))
            .flat_map(|other| other.districts.iter().copied())
        {
            if let Some(d) = game.districts.get(id)
                && crate::ordinary_content::diplomatic_quarter_district(rules, &d.kind)
            {
                districts.insert(id, DistrictFacts::from_district(d, true));
            }
        }
    }
    let confirming_dam = matches!(item, Production::District { kind, .. } if kind == "dam");
    let river_edges = if confirming_dam {
        for (id, d) in game.districts.iter().filter(|(_, d)| {
            d.kind == "dam"
                && d.construction == ConstructionStatus::Complete
                && (player.cities.contains(&d.city) || player.visible.contains(&d.plot))
        }) {
            districts
                .entry(id)
                .or_insert_with(|| DistrictFacts::from_district(d, false));
        }
        Cow::Owned(
            game.board
                .river_edges
                .iter()
                .filter(|(a, b)| {
                    player.known_plots.contains_key(a) && player.known_plots.contains_key(b)
                })
                .copied()
                .collect(),
        )
    } else {
        Cow::Borrowed(&game.board.river_edges)
    };
    let mut natural_wonders = BTreeSet::new();
    let geography = &game.systems.geography;
    if player.discovered.contains(&site)
        && let Some(knowledge) = geography.knowledge.get(&c.owner)
        && knowledge.wonders.iter().any(|id| {
            geography
                .wonders
                .get(id)
                .is_some_and(|w| w.tiles.contains(&site))
        })
    {
        natural_wonders.insert(site);
    }
    let map = PlacementMap {
        geometry,
        tiles,
        districts,
        natural_wonders,
        continents: &geography.continents,
        contaminated: active_fallout(game)
            .filter(|p| *p == site && player.visible.contains(p))
            .collect(),
        coastal_flood: CoastalFlood::Game(game),
        river_edges,
        rivers: OnceCell::new(),
    };
    let mut facts = placement_facts(game, c.owner);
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
        content: &ContentAccess::new(rules, player),
        city_id: city,
        city: c,
        city_facts: &city_facts,
        facts: &facts,
        map: &map,
        expedition_destination: expedition_destination(game),
        speed_percent: crate::environment::speed_percent(game),
        fundable_successors: None,
        district_discovery: None,
    };
    let method = currency.map_or(AcquisitionMethod::Selection, |currency| {
        AcquisitionMethod::Purchase {
            faith: currency == Currency::Faith,
        }
    });
    let assessment = eligibility(&context, item, method, None)?;
    match assessment.uncertain {
        Some(reason) => Err(format!("construction placement unconfirmed: {reason}")),
        None => Ok(()),
    }
}

#[derive(Clone, Copy)]
struct ConstructionContext<'a> {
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
    district_discovery: Option<&'a CityDistrictDiscovery<'a>>,
}

struct DistrictDiscovery<'a> {
    unlocked: BTreeMap<&'a str, DisclosedDistrict<'a>>,
    hallstatt: bool,
    religious_convert: bool,
    preserve_feature: bool,
    specialty_capacity_bonus: usize,
}

struct DisclosedDistrict<'a> {
    id: DistrictTypeId,
    def: &'a DistrictDef,
    family: Option<&'a str>,
}

impl<'a> DistrictDiscovery<'a> {
    fn new(content: &ContentAccess<'a>, districts: &CompiledDistricts<'a>) -> Self {
        use civilization::traits::{Trait, has, specialty_district_capacity_bonus};
        let (rules, player) = (content.rules, content.player);
        Self {
            unlocked: districts
                .iter()
                .filter(|(_, kind, def)| {
                    *kind != "city_center"
                        && district_unlock(content, kind, &def.requirements).is_ok()
                })
                .map(|(id, kind, def)| {
                    let family =
                        civilization::infrastructure::root(rules, ContentKind::District, kind).ok();
                    (kind, DisclosedDistrict { id, def, family })
                })
                .collect(),
            hallstatt: has(rules, player, Trait::Hallstatt),
            religious_convert: has(rules, player, Trait::ReligiousConvert),
            preserve_feature: has(rules, player, Trait::NineDragonRiverDelta),
            specialty_capacity_bonus: specialty_district_capacity_bonus(rules, player) as usize,
        }
    }
}

struct CityDistrictDiscovery<'a> {
    catalog: &'a DistrictDiscovery<'a>,
    placed: BTreeMap<(PlotId, DistrictTypeId), DistrictId>,
    present_families: BTreeSet<&'a str>,
    specialty_count: usize,
}

impl<'a> CityDistrictDiscovery<'a> {
    fn new(
        catalog: &'a DistrictDiscovery<'a>,
        rules: &'a Ruleset,
        map: &PlacementMap<'a>,
        city: CityId,
        compiled: &CompiledDistricts<'a>,
    ) -> Self {
        let mut placed = BTreeMap::new();
        let mut present_families = BTreeSet::new();
        let mut specialty_count = 0;
        for (&id, d) in map.districts.iter().filter(|(_, d)| d.city == city) {
            if d.construction == ConstructionStatus::Placed
                && let Some(kind) = d.installed_kind
            {
                // Keep the first district in stable ID order, as a scan would.
                placed.entry((d.plot, kind)).or_insert(id);
            }
            if let Ok(family) =
                civilization::infrastructure::root(rules, ContentKind::District, d.kind)
            {
                present_families.insert(family);
            }
            if d.installed_kind
                .is_some_and(|kind| compiled.definition(kind).specialty)
            {
                specialty_count += 1;
            }
        }
        Self {
            catalog,
            placed,
            present_families,
            specialty_count,
        }
    }
}

fn district_unlock(
    content: &ContentAccess<'_>,
    kind: &str,
    requirements: &Requirements,
) -> Result<(), &'static str> {
    if !content.available(ContentKind::District, kind) {
        return Err("district unavailable to this civilization");
    }
    let (rules, player) = (content.rules, content.player);
    // Mandate adds an earlier ordinary Canal technology route. Custom
    // technologies and all other installed requirements retain authority.
    let unlocked = if requirements.technology.as_deref() == Some("steam_power")
        && civilization::is_kind(rules, civilization::ContentKind::District, kind, "canal")
        && civilization::traits::has(rules, player, civilization::traits::Trait::MandateHeaven)
    {
        (player.technologies.contains("masonry") || player.technologies.contains("steam_power"))
            && requirements
                .civic
                .as_ref()
                .is_none_or(|key| player.civics.contains(key))
            && requirements
                .resource
                .as_ref()
                .is_none_or(|key| player.resources.get(key).is_some_and(|amount| *amount > 0))
    } else {
        super::requirements_met(player, requirements)
    };
    unlocked.then_some(()).ok_or("district prerequisites unmet")
}

fn ordinary_district_site(
    map: &PlacementMap<'_>,
    plot: PlotId,
    center: PlotId,
    family: &str,
    uncertain: &mut Option<String>,
) -> Result<(), String> {
    match family {
        "aqueduct" => {
            if map.geometry.distance(plot, center) != Some(1) {
                return Err("Aqueduct requires an adjacent City Center".into());
            }
            let sources = map
                .geometry
                .neighbors(plot)
                .into_iter()
                .filter(|&p| p != center);
            require(
                map.any(sources, |p| {
                    let river = map.river_edge(plot, p);
                    let spring = map.check(p, |tile| {
                        tile.terrain == TileTerrain::Mountain
                            || tile.feature == Some(Feature::Oasis)
                    });
                    if river == Check::Yes || spring == Check::Yes {
                        Check::Yes
                    } else {
                        river.or(spring).or(map.lake(p))
                    }
                }),
                "Aqueduct requires an adjacent Mountain, Oasis, Lake, or river edge away from the City Center",
                uncertain,
            )
        }
        "encampment" | "preserve" => {
            let adjacent_center =
                Check::from(map.geometry.distance(plot, center) == Some(1))
                    .or(map.any(map.geometry.neighbors(plot), |p| {
                        map.check(p, |tile| tile.city.is_some())
                    }));
            let message = if family == "encampment" {
                "Encampment cannot adjoin a City Center"
            } else {
                "Preserve cannot adjoin a City Center"
            };
            require(adjacent_center.not(), message, uncertain)
        }
        "aerodrome" => require(
            map.check(plot, |p| !p.hills),
            "Aerodrome requires flat land",
            uncertain,
        ),
        "harbor" | "water_park" => {
            let message = if family == "harbor" {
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
    kind: &str,
    uncertain: &mut Option<String>,
    virtual_water: Option<PlotId>,
    bonus: bool,
) -> Result<(Option<DistrictId>, &'a DistrictDef), String> {
    let ConstructionContext {
        content,
        city_id: city,
        city: c,
        city_facts,
        facts,
        map,
        district_discovery,
        ..
    } = *context;
    let (rules, player) = (content.rules, content.player);
    let catalog = district_discovery.map(|d| d.catalog);
    let disclosed = catalog.and_then(|d| d.unlocked.get(kind));
    let def = if let Some(disclosed) = disclosed {
        disclosed.def
    } else {
        let def = rules.districts.get(kind).ok_or("unknown district")?;
        district_unlock(content, kind, &def.requirements)?;
        def
    };
    let distance = map.geometry.distance(c.plot, plot);
    if kind == "city_center" || !c.territory.contains(&plot) || distance.is_none_or(|d| d > 3) {
        return Err("invalid district plot".into());
    }
    if facts.protected_plots.contains(&plot) {
        return Err("national park plot protected".into());
    }
    let existing = || map.districts.iter().filter(|(_, d)| d.city == city);
    let placed = district_discovery.map_or_else(
        || {
            existing()
                .find(|(_, d)| {
                    d.plot == plot && d.kind == kind && d.construction == ConstructionStatus::Placed
                })
                .map(|(&id, _)| id)
        },
        |d| disclosed.and_then(|kind| d.placed.get(&(plot, kind.id)).copied()),
    );
    if let Some(id) = placed {
        if map.contaminated.contains(&plot) {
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
    let family = disclosed.map_or_else(
        || civilization::infrastructure::root(rules, ContentKind::District, kind).ok(),
        |d| d.family,
    );
    let has_family = |family| {
        district_discovery.map_or_else(
            || {
                existing().any(|(_, d)| {
                    civilization::infrastructure::root(rules, ContentKind::District, d.kind).ok()
                        == Some(family)
                })
            },
            |d| d.present_families.contains(family),
        )
    };
    if crate::ordinary_content::government_plaza_district(rules, kind)
        && map.districts.values().any(|d| {
            player.cities.contains(&d.city)
                && crate::ordinary_content::government_plaza_district(rules, d.kind)
        })
    {
        return Err("Government Plaza already present in empire".into());
    }
    if crate::ordinary_content::diplomatic_quarter_district(rules, kind)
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
    if !bonus && !def.naval_passage && kind != "dam" && family.is_some_and(has_family) {
        return Err("district already present".into());
    }
    let exclusion = match family {
        Some("entertainment_complex") => Some(("water_park", "Water Park")),
        Some("water_park") => Some(("entertainment_complex", "Entertainment Complex")),
        _ => None,
    };
    if let Some((other_family, other_name)) = exclusion
        && has_family(other_family)
    {
        return Err(format!("city already has a {other_name}"));
    }
    if def.specialty
        && district_discovery.map_or_else(
            || {
                existing()
                    .filter(|(_, d)| rules.districts.get(d.kind).is_some_and(|d| d.specialty))
                    .count()
            },
            |d| d.specialty_count,
        ) >= crate::city_economy::specialty_district_cap(c.population)
            + catalog.map_or_else(
                || civilization::traits::specialty_district_capacity_bonus(rules, player) as usize,
                |d| d.specialty_capacity_bonus,
            )
            + city_facts.extra_specialty_districts as usize
    {
        return Err("specialty district population limit".into());
    }
    if c.population < def.population_required {
        return Err("district population requirement unmet".into());
    }
    use crate::civilization::traits::{Trait, has};
    if def.specialty
        && distance == Some(1)
        && catalog.map_or_else(|| has(rules, player, Trait::Hallstatt), |d| d.hallstatt)
    {
        return Err("Gaul specialty districts cannot adjoin a City Center".into());
    }
    civilization::complete::validate_new_district_owner(
        rules,
        kind,
        catalog.map_or_else(
            || has(rules, player, Trait::ReligiousConvert),
            |d| d.religious_convert,
        ),
    )?;
    let preserve_feature = catalog.map_or_else(
        || has(rules, player, Trait::NineDragonRiverDelta),
        |d| d.preserve_feature,
    );
    let tile = map.tile(plot);
    check_feature_clearing(player, preserve_feature, facts, tile, uncertain)?;
    require(
        check_tile(tile, |tile| {
            tile.resource.as_ref().is_none_or(|key| {
                rules.resources.get(key).is_none_or(|resource| {
                    resource.class != ResourceClass::Bonus
                        || resource
                            .harvest
                            .as_ref()
                            .is_some_and(|h| player.technologies.contains(&h.technology))
                })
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
                && p.resource.as_ref().is_none_or(|key| {
                    rules.resources.get(key).is_none_or(|resource| {
                        resource.class == ResourceClass::Bonus
                            || resource
                                .reveal_technology
                                .as_ref()
                                .is_some_and(|tech| !player.technologies.contains(tech))
                    })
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
    if let Some(family) = family {
        ordinary_district_site(map, plot, c.plot, family, uncertain)?;
    }
    if preserve_feature && def.specialty && !def.coastal && kind != "thanh" {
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
        kind,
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
    if matches!(kind, "seowon" | "acropolis") {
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
    kind: &str,
    plot: PlotId,
    placed: Option<DistrictId>,
    currency: Currency,
) -> Result<DistrictPurchasePlan, String> {
    let terms = context
        .city_facts
        .district_purchase
        .ok_or("item cannot be purchased with this currency")?;
    let (site, construction_cost) = if let Some(id) = placed {
        (
            DistrictPurchaseSite::Placed(id),
            context.map.districts[&id]
                .construction_cost
                .ok_or("placed district cost unavailable")?,
        )
    } else {
        let construction_cost = crate::district_pricing::quote(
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
        .ok_or("district construction cost unavailable")?;
        (
            DistrictPurchaseSite::New {
                plot,
                construction_cost,
            },
            construction_cost,
        )
    };
    let currency_cost = terms
        .cost(construction_cost, currency, context.facts.start_era)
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
    let Some(kind) = context.content.rules.districts.iter().find_map(|(k, d)| {
        (d.naval_passage && context.content.available(ContentKind::District, k)).then_some(k)
    }) else {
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
            if district_placement(context, side, kind, &mut uncertain, Some(plot), true).is_err() {
                combinations.clear();
                break;
            }
            if uncertain.is_some() {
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
                                kind: kind.clone(),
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
    kind: &str,
    uncertain: &mut Option<String>,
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
    let def = rules.wonders.get(kind).ok_or("unknown wonder")?;
    if !facts.start_era.allows_wonder(rules, def) {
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
    if let Some(site) = facts.wonder_sites.get(&plot) {
        if site.city != city || site.kind != kind || site.status != ConstructionStatus::Placed {
            return Err("plot reserved by another wonder site".into());
        }
        if map.contaminated.contains(&plot) {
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
    if facts.own_wonders_in_progress.contains_key(kind) {
        return Err("another city already started this wonder".into());
    }
    if map.contaminated.contains(&plot) {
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
    check_feature_clearing(player, false, facts, tile, uncertain)?;
    require(
        check_tile(tile, |p| {
            p.resource.as_ref().is_none_or(|key| {
                rules.resources.get(key).is_some_and(|r| match r.class {
                    ResourceClass::Bonus => r
                        .harvest
                        .as_ref()
                        .is_some_and(|h| player.technologies.contains(&h.technology)),
                    ResourceClass::Luxury => false,
                    ResourceClass::Strategic => {
                        r.reveal_technology
                            .as_ref()
                            .is_some_and(|t| !player.technologies.contains(t))
                            && !facts.revealed_resources.contains(key)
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
    for placement in &def.placement {
        use WonderPlacement::*;
        let check = match placement {
            FoundedReligion => Check::from(player.religion.is_some()),
            Land => check_tile(tile, |p| {
                !super::is_water(p) && p.terrain != TileTerrain::Mountain
            }),
            Flat => check_tile(tile, |p| !p.hills),
            Hills => check_tile(tile, |p| p.hills),
            Water => check_tile(tile, super::is_water),
            Coast => {
                check_tile(tile, |p| p.terrain == TileTerrain::Coast).and(map.lake(plot).not())
            }
            Lake => map.lake(plot),
            Mountain => check_tile(tile, |p| p.terrain == TileTerrain::Mountain),
            AdjacentLand => map.any(adjacent.iter().copied(), |id| {
                map.check(id, |p| !super::is_water(p))
            }),
            AdjacentCoast => map.any(adjacent.iter().copied(), |id| {
                map.check(id, super::is_water).and(map.lake(id).not())
            }),
            River | AdjacentRiver => check_tile(tile, |p| p.river),
            AdjacentMountain => map.any(adjacent.iter().copied(), |id| {
                map.check(id, |p| p.terrain == TileTerrain::Mountain)
            }),
            AdjacentDistrict(k) => map.any(adjacent.iter().copied(), |id| {
                if k == "city_center" {
                    Check::from(id == c.plot)
                } else {
                    map.district(rules, city, id, k, false)
                }
            }),
            AdjacentBuilding(k) => map.any(adjacent.iter().copied(), |id| {
                map.district(rules, city, id, k, true)
            }),
            AdjacentDistrictWithBuilding(district, building) => {
                map.any(adjacent.iter().copied(), |id| {
                    map.district(rules, city, id, district, false)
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
                    && rules
                        .resources
                        .get(k)
                        .and_then(|r| r.reveal_technology.as_ref())
                        .is_some_and(|t| !player.technologies.contains(t));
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
                                    Some(d) if d.kind == "harbor" => count += 1,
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
            Bridge => match crate::bridges::axes(map.geometry, plot, |id| map.tile(id).cloned()) {
                Some(axes) => Check::from(!axes.is_empty()),
                None => Check::Unknown,
            },
        };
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
    pub(crate) resource_payment: Option<ResourcePayment>,
    pub(crate) district_purchase: Option<DistrictPurchasePlan>,
}

pub(crate) const INSUFFICIENT_STRATEGIC_STOCK: &str = "insufficient strategic stock";

/// Additional recruitment gates for a successor of the same domain and rank.
/// Its predecessors already share the same coast and harbor requirement.
fn can_recruit_successor(
    content: &ContentAccess<'_>,
    city: &City,
    city_facts: &CityConstructionFacts,
    facts: &ConstructionFacts,
    order: &UnitOrder,
    method: AcquisitionMethod,
) -> bool {
    let (rules, player) = (content.rules, content.player);
    let def = &rules.units[order.as_str()];
    if matches!(
        order.as_str(),
        "great_prophet" | "naturalist" | "warrior_monk"
    ) || def.can_found && (player.kind != PlayerKind::Major || city.population < 2)
        || !super::requirements_met(player, &def.requirements)
    {
        return false;
    }
    let key = PurchaseItem::Unit(order.clone());
    if def.can_trade && facts.trader_capacity_available != Some(true)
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
    city.production_bank.invested(item) <= 0 && !city.production_bank.has_historical_payment(item)
}

fn new_unit_commitment(city: &City, item: &Production, method: AcquisitionMethod) -> bool {
    match method {
        AcquisitionMethod::Production | AcquisitionMethod::UpdatingUnit => false,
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

/// A catalog unit has passed owner availability and prerequisites.
#[derive(Clone, Copy)]
struct ObservedUnit<'a> {
    def: &'a UnitDef,
    successors: &'a OnceCell<Vec<UnitOrder>>,
    recruitment: Option<&'a Result<(), RecruitmentDenial>>,
}

#[derive(Clone, Copy)]
enum EligibleCandidate<'a> {
    Unit(ObservedUnit<'a>),
    Building(IndexedBuilding<'a, 'a>),
    Project(&'a ProjectDef),
}

fn eligibility(
    context: &ConstructionContext<'_>,
    item: &Production,
    method: AcquisitionMethod,
    eligible_candidate: Option<EligibleCandidate<'_>>,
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
    let observed_unit = match eligible_candidate {
        Some(EligibleCandidate::Unit(unit)) => Some(unit),
        _ => None,
    };
    let mut assessment = AcquisitionAssessment::default();
    let unknown = &mut assessment.uncertain;
    let scheduled = || {
        c.production
            .iter()
            .chain(&c.production_bank.queue)
            .filter(|_| matches!(method, AcquisitionMethod::Queue))
    };
    let working_or_scheduled = |district: &DistrictFacts<'_>| {
        !district.pillaged
            && (district.construction == ConstructionStatus::Complete
                || scheduled().any(|order| {
                    matches!(order, Production::District { plot, kind, .. }
                        if *plot == district.plot && kind == district.kind)
                }))
    };
    if !facts.blocked_production.is_empty()
        && item_key(item).is_some_and(|key| facts.blocked_production.contains(&key))
    {
        return Err("production blocked by world congress".into());
    }
    let requirements = match item {
        Production::Unit(k) => {
            let d = observed_unit
                .map(|unit| unit.def)
                .or_else(|| rules.units.get(k.as_str()))
                .ok_or("unknown unit")?;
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
            let recruitment =
                observed_unit.map_or_else(|| cf.unit_recruitment.get(k), |unit| unit.recruitment);
            gate(recruitment, unknown)?;
            // Selected orders finish even if capacity falls. Switching away retains the
            // bank but resuming is a new selection; simultaneous orders do not reserve slots.
            if d.can_trade
                && !matches!(
                    method,
                    AcquisitionMethod::Production | AcquisitionMethod::UpdatingUnit
                )
                && facts.trader_capacity_available != Some(true)
            {
                return Err("trader capacity reached".into());
            }
            if d.class == UnitClass::Religious
                || matches!(k.as_str(), "great_prophet" | "naturalist" | "warrior_monk")
            {
                return Err(
                    "religious units require explicit faith purchase or great person recruitment"
                        .into(),
                );
            }
            if observed_unit.is_none() {
                let available = unit_economy::availability_with_content(content, k.as_str())
                    .ok_or("unknown unit")?;
                if !available.owned_identity {
                    return Err("unit unavailable to this civilization".into());
                }
                if available.hard_obsolete {
                    return Err("unit permanently obsolete".into());
                }
                if !available.unlocked {
                    return Err("unit research requirements missing".into());
                }
            }
            if d.can_found && (player.kind != PlayerKind::Major || c.population < 2) {
                return Err("settler requires major civilization and population two".into());
            }
            if d.domain == Domain::Sea {
                require(
                    Check::from(
                        deployment_district_plots(rules, c, map, "harbor")
                            .next()
                            .is_some(),
                    )
                    .or(map.any(map.geometry.neighbors(c.plot), |id| {
                        map.check(id, super::is_water)
                    })),
                    "naval unit requires coastal city or operating harbor",
                    unknown,
                )?;
            }
            let new_commitment = new_unit_commitment(c, item, method);
            let retained = cf.resource_retained_percent.unwrap_or(100);
            if checks_unit_supersession(c, item, method) {
                let derive = || {
                    unit_economy::fundable_training_successors(
                        content,
                        k,
                        retained,
                        context.speed_percent,
                        cf.has_military_academy,
                    )
                };
                let derived;
                let successors = if let Some(projected) = context.fundable_successors {
                    projected
                } else if let Some(unit) = observed_unit {
                    unit.successors.get_or_init(derive)
                } else {
                    derived = derive();
                    &derived
                };
                if successors.iter().any(|successor| {
                    can_recruit_successor(content, c, cf, facts, successor, method)
                }) {
                    return Err("unit superseded by a strategically affordable successor".into());
                }
                if new_commitment && !matches!(method, AcquisitionMethod::Queue) {
                    assessment.resource_payment =
                        crate::formation_production::city_resource_cost_at_speed(
                            d,
                            k,
                            retained,
                            context.speed_percent,
                            cf.has_military_academy,
                        );
                    if !unit_economy::can_pay_available(
                        player,
                        assessment.resource_payment.as_ref(),
                    ) {
                        return Err(INSUFFICIENT_STRATEGIC_STOCK.into());
                    }
                }
            }
            &d.requirements
        }
        Production::Building(k) => {
            let indexed = match eligible_candidate {
                Some(EligibleCandidate::Building(building)) => Some(building),
                _ => None,
            };
            let d = match indexed {
                Some(building) => building.definition,
                None => rules.buildings.get(k).ok_or("unknown building")?,
            };
            let status = |buildings: &BuildingInventory| match indexed {
                Some(building) => buildings.indexed_status(building.names, building.id),
                None => buildings.status(k),
            };
            gate(cf.building_restrictions.get(k), unknown)?;
            if !content.available(ContentKind::Building, k) {
                return Err("building unavailable to this civilization".into());
            }
            if k == "hydroelectric_dam"
                && map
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
                        && civilization::is_kind(
                            rules,
                            ContentKind::District,
                            district.kind,
                            &d.district,
                        )
                })
                .ok_or("building district missing")?;
            if map.contaminated.contains(&district.plot) {
                return Err("building district is contaminated by fallout".into());
            }
            let buildings = district.buildings.ok_or("own building state unavailable")?;
            let scheduled_buildings = || {
                scheduled().filter_map(|order| match order {
                    Production::Building(key) => Some(key),
                    _ => None,
                })
            };
            if buildings.installed().any(|actual| {
                actual != k
                    && civilization::infrastructure::same_family(
                        rules,
                        ContentKind::Building,
                        actual,
                        k,
                    )
            }) {
                return Err("building replacement family already present".into());
            }
            match status(buildings) {
                Some(BuildingStatus::Pillaged) => {
                    return Err("pillaged building requires repair production".into());
                }
                Some(BuildingStatus::Intact) => return Err("building already present".into()),
                None => {}
            }
            if d.prerequisite_building.as_ref().is_some_and(|key| {
                !buildings
                    .unpillaged()
                    .chain(scheduled_buildings())
                    .any(|actual| civilization::is_kind(rules, ContentKind::Building, actual, key))
            }) {
                return Err("prerequisite building missing".into());
            }
            if !d.prerequisite_building_any.is_empty()
                && !d.prerequisite_building_any.iter().any(|base| {
                    buildings
                        .unpillaged()
                        .chain(scheduled_buildings())
                        .any(|actual| {
                            civilization::is_kind(rules, ContentKind::Building, actual, base)
                        })
                })
            {
                return Err("alternative prerequisite building missing".into());
            }
            if d.mutually_exclusive_buildings.iter().any(|base| {
                buildings
                    .installed()
                    .chain(scheduled_buildings())
                    .any(|actual| civilization::is_kind(rules, ContentKind::Building, actual, base))
            }) {
                return Err("mutually exclusive building already present".into());
            }
            &d.requirements
        }
        Production::District { kind, plot, layout } => {
            let (placed, def) = district_placement(context, *plot, kind, unknown, None, false)?;
            if kind == "dam" {
                assessment.dam_river_unconfirmed = map.dam(*plot, placed.is_some(), unknown)?;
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
                    context, kind, *plot, placed, currency,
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
            if c.production_bank.investments.iter().any(|entry| {
                matches!(&entry.item, Production::Wonder {kind:k, .. } if k == kind && entry.item != *item)
            }) {
                return Err("city is already constructing this wonder on another plot".into());
            }
            wonder_placement(context, *plot, kind, unknown)?;
            if crate::canals::is_panama(rules, kind) {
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
            } else if crate::bridges::is_bridge(rules, kind) {
                let WonderLayout::Bridge { axis } = layout else {
                    return Err("bridge requires an explicit axis".into());
                };
                if crate::bridges::endpoints(map.geometry, *plot, *axis).is_none() {
                    return Err("malformed bridge axis".into());
                }
                // A retained physical commitment is not reoriented on resume.
                if !facts.wonder_sites.contains_key(plot) {
                    match crate::bridges::axes(map.geometry, *plot, |id| map.tile(id).cloned()) {
                        Some(axes) if axes.contains(axis) => {}
                        Some(_) => return Err("invalid bridge span".into()),
                        None => {
                            unknown.get_or_insert("bridge span terrain unavailable".into());
                        }
                    }
                }
            } else if !matches!(layout, WonderLayout::SinglePlot) {
                return Err("wonder does not support the selected layout".into());
            }
            &rules.wonders[kind].requirements
        }
        Production::Project(k) => {
            let kind = k.as_str();
            let d = match eligible_candidate {
                Some(EligibleCandidate::Project(definition)) => Some(definition),
                _ => rules.projects.get(kind),
            }
            .ok_or("unknown project")?;
            if facts.blocked_projects.contains(kind) {
                return Err("production blocked by world congress".into());
            }
            gate(cf.project_restrictions.get(k), unknown)?;
            if d.district.as_ref().is_some_and(|base| {
                !map.districts.values().any(|district| {
                    district.city == city
                        && working_or_scheduled(district)
                        && civilization::is_kind(rules, ContentKind::District, district.kind, base)
                })
            }) {
                return Err("project district missing".into());
            }
            if SpaceProject::from_key(kind)
                .is_some_and(|project| !project.allows_at(player, context.expedition_destination))
            {
                return Err("space project sequence unmet".into());
            }
            if matches!(
                method,
                AcquisitionMethod::Selection | AcquisitionMethod::QueuePromotion
            ) && !(c.production_bank.invested(item) <= 0
                && c.production_bank.has_historical_payment(item))
            {
                assessment.resource_payment = project_resource_quote(d, context.speed_percent);
                if !unit_economy::can_pay_available(player, assessment.resource_payment.as_ref()) {
                    return Err(INSUFFICIENT_STRATEGIC_STOCK.into());
                }
            }
            &d.requirements
        }
        Production::Repair(target) => {
            if matches!(method, AcquisitionMethod::Purchase { .. }) {
                return Err("repairs require city production".into());
            }
            let id = target.district();
            let district = map
                .districts
                .get(&id)
                .filter(|d| d.city == city && c.districts.contains(&id))
                .ok_or("repair target belongs to another city")?;
            if district.construction != ConstructionStatus::Complete {
                return Err("unfinished district cannot be repaired".into());
            }
            if map.contaminated.contains(&district.plot) {
                return Err("repair district is contaminated by fallout".into());
            }
            match target {
                crate::tactics::RepairTarget::District(_) if district.pillaged => {}
                crate::tactics::RepairTarget::District(_) => {
                    return Err("district is intact".into());
                }
                crate::tactics::RepairTarget::Building { building, .. } => {
                    if district.pillaged {
                        return Err("repair district before its buildings".into());
                    }
                    let buildings = district.buildings.ok_or("own building state unavailable")?;
                    if !buildings.is_pillaged(building) {
                        return Err("building is intact or not present".into());
                    }
                    let def = rules
                        .buildings
                        .get(building)
                        .ok_or("unknown repair building")?;
                    if def
                        .prerequisite_building
                        .as_ref()
                        .is_some_and(|key| !buildings.is_unpillaged(key))
                        || !def.prerequisite_building_any.is_empty()
                            && !def
                                .prerequisite_building_any
                                .iter()
                                .any(|key| buildings.is_unpillaged(key))
                    {
                        return Err("repair prerequisite building first".into());
                    }
                }
            }
            return Ok(assessment);
        }
    };
    if eligible_candidate.is_none() && !super::requirements_met(player, requirements) {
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
    family: &'a str,
) -> impl Iterator<Item = PlotId> + 'a {
    c.districts
        .iter()
        .filter_map(move |id| map.districts.get(id))
        .filter(move |d| {
            d.construction == ConstructionStatus::Complete
                && !d.pillaged
                && civilization::is_kind(rules, ContentKind::District, d.kind, family)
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
                for harbor in deployment_district_plots(rules, c, map, "harbor") {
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
                plots.extend(deployment_district_plots(rules, c, map, "encampment"));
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

fn observed_deployment_occupants(rules: &Ruleset, o: &Observation) -> Vec<DeploymentOccupant> {
    deployment_occupants(
        rules,
        o.units
            .iter()
            .map(|(_, u)| (u.owner, u.plot, u.kind.as_str(), u.embarked, u.hp)),
        o.great_person_occupants.iter().copied(),
        |plot| crate::bridges::observed_deck(rules, o, plot),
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

    pub(crate) fn observed(rules: &Ruleset, o: &'a Observation) -> Option<Self> {
        Some(Self {
            map: observed_map(o, None)?,
            occupants: observed_deployment_occupants(rules, o),
        })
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
            let mut harbors: Vec<_> = deployment_district_plots(rules, city, map, "harbor")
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
            choices.push((
                city.plot,
                map.check(city.plot, land_deployment_terrain),
            ));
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

    /// Some(false) for a known slot, Some(true) for a slot possibly under fog.
    pub(crate) fn availability(
        &self,
        rules: &Ruleset,
        city: &City,
        admiral: bool,
        source: Option<PlotId>,
    ) -> Option<bool> {
        Self::candidate_availability(self.candidates(rules, city, admiral, source))
    }

    fn candidate_availability(candidates: impl Iterator<Item = (PlotId, Check)>) -> Option<bool> {
        let check = candidates
            .fold(Check::No, |prior, (_, check)| prior.or(check));
        match check {
            Check::Yes => Some(false),
            Check::Unknown => Some(true),
            Check::No => None,
        }
    }
}

fn recruitment_deployment(
    rules: &Ruleset,
    c: &City,
    key: &str,
    air_deployment_plots: &BTreeSet<PlotId>,
    map: &PlacementMap<'_>,
    occupants: &[DeploymentOccupant],
) -> Check {
    if rules
        .units
        .get(key)
        .is_some_and(|d| d.domain == Domain::Air)
    {
        return map.any(air_deployment_plots.iter().copied(), |plot| {
            air_deployment_slot(c.owner, plot, map.tile(plot), occupants)
        });
    }
    map.any(deployment_candidates(rules, c, key, map, true), |plot| {
        deployment_slot(rules, c, key, map, occupants, plot)
    })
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
) -> Result<AcquisitionAssessment, String> {
    let c = game.cities.get(city).ok_or("unknown city")?;
    let player = game.players.get(c.owner).ok_or("unknown owner")?;
    let content = ContentAccess::new(rules, player);
    let speed_percent = crate::environment::speed_percent(game);
    let successors = if let Production::Unit(order) = item
        && checks_unit_supersession(c, item, method)
    {
        let retained = unit_economy::adapter::acquisition_retained_percent(game, city);
        let has_academy = crate::formation_production::has_military_academy(rules, game, city);
        unit_economy::fundable_training_successors(
            &content,
            order,
            retained,
            speed_percent,
            has_academy,
        )
    } else {
        Vec::new()
    };
    let successor_items: Vec<_> = successors.iter().cloned().map(Production::Unit).collect();
    let orders = std::iter::once(item).chain(&successor_items);
    let quotes = super::PurchaseQuotes::new(rules, game, c.owner);
    let mut cf = city_facts(&quotes, city, orders.clone(), None).ok_or("unknown city")?;
    if matches!(item, Production::District { .. })
        && matches!(method, AcquisitionMethod::Purchase { .. })
    {
        cf.district_purchase = district_purchase_terms(rules, game, city);
    }
    let mut facts = placement_facts(game, c.owner);
    if matches!(item, Production::District { .. }) {
        facts.district_pricing = crate::district_pricing::context(rules, game, c.owner);
    }
    // Unrelated construction and automatic production continuation need no capacity scan.
    if !matches!(method, AcquisitionMethod::Production)
        && orders.clone().any(|item| {
            matches!(item, Production::Unit(order)
            if rules.units.get(order.as_str()).is_some_and(|def| def.can_trade))
        })
    {
        facts.trader_capacity_available = Some(
            super::owned_trader_count(rules, game, c.owner)
                < super::trade_capacity(rules, game, c.owner),
        );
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
    let map = truth_map(game);
    let context = ConstructionContext {
        content: &content,
        city_id: city,
        city: c,
        city_facts: &cf,
        facts: &facts,
        map: &map,
        expedition_destination: expedition_destination(game),
        speed_percent,
        fundable_successors: Some(&successors),
        district_discovery: None,
    };
    let assessment = eligibility(&context, item, method, None)?;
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
        &Production::Building(key.into()),
        AcquisitionMethod::Production,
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
    let Some(cf) = city_facts(&quotes, city, &[], None) else {
        return vec![];
    };
    let facts = placement_facts(game, c.owner);
    let map = truth_map(game);
    let context = ConstructionContext {
        content: &ContentAccess::new(rules, player),
        city_id: city,
        city: c,
        city_facts: &cf,
        facts: &facts,
        map: &map,
        expedition_destination: expedition_destination(game),
        speed_percent: crate::environment::speed_percent(game),
        fundable_successors: None,
        district_discovery: None,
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
    let cf = city_facts(&quotes, city, &[], None).ok_or("unknown city")?;
    let mut facts = placement_facts(game, c.owner);
    if crate::culture::protected_plot(game, plot) {
        facts.protected_plots.insert(plot);
    }
    let map = truth_map(game);
    let context = ConstructionContext {
        content: &ContentAccess::new(rules, player),
        city_id: city,
        city: c,
        city_facts: &cf,
        facts: &facts,
        map: &map,
        expedition_destination: expedition_destination(game),
        speed_percent: crate::environment::speed_percent(game),
        fundable_successors: None,
        district_discovery: None,
    };
    let mut uncertain = None;
    wonder_placement(&context, plot, kind, &mut uncertain)?;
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
    truth_acquisition_assessment(rules, game, city, item, method).map(|_| ())
}

pub(super) fn truth_selection_payment(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
) -> Result<Option<ResourcePayment>, String> {
    truth_acquisition_assessment(rules, game, city, item, AcquisitionMethod::Selection)
        .map(|assessment| assessment.resource_payment)
}

pub(crate) fn queue_front_payment(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
) -> Result<Option<ResourcePayment>, String> {
    truth_acquisition_assessment(rules, game, city, item, AcquisitionMethod::QueuePromotion)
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

pub(crate) fn truth_can_enqueue(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
) -> Result<(), String> {
    truth_can_acquire(rules, game, city, item, AcquisitionMethod::Queue)
}

pub(super) fn truth_purchase_assessment(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
    faith: bool,
) -> Result<AcquisitionAssessment, String> {
    truth_acquisition_assessment(
        rules,
        game,
        city,
        item,
        AcquisitionMethod::Purchase { faith },
    )
}

pub(super) fn truth_can_place_district(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    plot: PlotId,
    kind: &str,
) -> Result<(), String> {
    truth_can_acquire(
        rules,
        game,
        city,
        &Production::District {
            kind: kind.into(),
            plot,
            layout: Default::default(),
        },
        AcquisitionMethod::Production,
    )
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

/// Some(false) if a slot is known, Some(true) if one may exist under fog, None if blocked.
pub(crate) fn observed_deployment(
    rules: &Ruleset,
    o: &Observation,
    city: CityId,
    c: &City,
    key: &str,
) -> Option<bool> {
    let definition = rules.units.get(key)?;
    let map = observed_map(o, None)?;
    let occupants = observed_deployment_occupants(rules, o);
    let slot = if definition.domain == Domain::Air {
        let Some(facts) = o
            .construction
            .as_ref()
            .and_then(|facts| facts.cities.get(&city))
        else {
            return Some(true);
        };
        recruitment_deployment(rules, c, key, &facts.air_deployment_plots, &map, &occupants)
    } else {
        map.any(deployment_candidates(rules, c, key, &map, false), |plot| {
            // Remembered impassable land terrain still rules out Warrior Monk deployment.
            if definition.domain == Domain::Land
                && o.known_tiles
                    .get(&plot)
                    .is_some_and(|p| !land_deployment_terrain(p))
            {
                return Check::No;
            }
            deployment_slot(rules, c, key, &map, &occupants, plot)
        })
    };
    match slot {
        Check::Yes => Some(false),
        Check::Unknown => Some(true),
        Check::No => None,
    }
}

/// Finite production and purchase choices and unconfirmed placements from actor knowledge.
pub fn observed_production_options(rules: &Ruleset, o: &Observation) -> Vec<Family> {
    observed_production_options_with_catalog(rules, o, None)
}

pub(crate) fn observed_production_options_with_catalog(
    rules: &Ruleset,
    o: &Observation,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> Vec<Family> {
    use crate::production::{QueueEdit, can_swap_active, check_append, check_direct_selection};
    let Some(facts) = o.construction.as_ref() else {
        return Vec::new();
    };
    // Validate imported empire context once, never once per city/plot candidate.
    let invalid_facts = (!facts
        .district_pricing
        .as_ref()
        .is_some_and(|context| context.valid_for(rules, &o.player, o.player_id)))
    .then(|| {
        let mut facts = facts.clone();
        facts.district_pricing = None;
        facts
    });
    let facts = invalid_facts.as_ref().unwrap_or(facts);
    let mut cities = o
        .cities
        .iter()
        .filter_map(|(id, view)| {
            let city = view.owned.as_ref().filter(|c| c.owner == o.player_id)?;
            Some((id, city, facts.cities.get(id)?))
        })
        .peekable();
    if cities.peek().is_none() {
        return Vec::new();
    }
    let standalone_districts;
    let compiled_districts = if let Some(catalog) = catalog {
        catalog.districts()
    } else {
        standalone_districts = CompiledDistricts::new(rules, None);
        &standalone_districts
    };
    let Some(map) = observed_map(o, Some(compiled_districts)) else {
        return Vec::new();
    };
    let content = ContentAccess::indexed(rules, &o.player);
    // Apply the owner-wide prerequisites before expanding the catalog into
    // per-city candidates.
    let non_spatial_items: Vec<_> =
        non_spatial_catalog(rules, Some(&content), catalog, None).collect();
    let prerequisites_met = |requirements| super::requirements_met(&o.player, requirements);
    // These gates apply to new sites and to existing commitments. Apply them
    // once per observation before expanding each catalog key across territory.
    let district_discovery = DistrictDiscovery::new(&content, compiled_districts);
    let wonders: Vec<_> = rules
        .wonders
        .iter()
        .filter(|(kind, def)| {
            !facts.completed_wonders.contains(*kind)
                && prerequisites_met(&def.requirements)
                && facts.start_era.allows_wonder(rules, def)
        })
        .map(|(kind, _)| {
            (
                kind,
                crate::canals::is_panama(rules, kind),
                crate::bridges::is_bridge(rules, kind),
            )
        })
        .collect();
    let occupants = observed_deployment_occupants(rules, o);
    let expedition_destination = o
        .expedition_destination_hundredths
        .unwrap_or(ExpeditionDestination::STANDARD);
    let mut out = Vec::new();
    for (city, c, cf) in cities {
        let city_districts =
            CityDistrictDiscovery::new(&district_discovery, rules, &map, *city, compiled_districts);
        let context = ConstructionContext {
            content: &content,
            city_id: *city,
            city: c,
            city_facts: cf,
            facts,
            map: &map,
            expedition_destination,
            speed_percent: o.game_speed_percent.unwrap_or(100),
            fundable_successors: None,
            district_discovery: Some(&city_districts),
        };
        let mut items = Vec::new();
        for &plot in &c.territory {
            for (&kind, district) in &district_discovery.unlocked {
                if !district.def.naval_passage {
                    items.push(Production::District {
                        kind: kind.into(),
                        plot,
                        layout: DistrictLayout::SinglePlot,
                    });
                } else if let Some(d) = map.districts.values().find(|d| {
                    d.plot == plot && d.city == *city && d.installed_kind == Some(district.id)
                }) {
                    items.push(Production::District {
                        kind: kind.into(),
                        plot,
                        layout: d.layout.clone(),
                    });
                } else if let Some(pairs) =
                    crate::canals::ordinary_port_pairs(map.geometry, plot, None, |id| {
                        map.tile(id).cloned()
                    })
                {
                    items.extend(pairs.into_iter().map(|ports| Production::District {
                        kind: kind.into(),
                        plot,
                        layout: DistrictLayout::NavalPassage { ports },
                    }));
                }
            }
        }
        for &plot in &c.territory {
            for &(kind, panama, bridge) in &wonders {
                if panama {
                    items.extend(canal_plans(&context, plot).0.into_iter().map(|plan| {
                        Production::Wonder {
                            kind: kind.clone(),
                            plot,
                            layout: WonderLayout::Canal(plan),
                        }
                    }));
                } else if bridge && !facts.wonder_sites.contains_key(&plot) {
                    let axes = crate::bridges::axes(map.geometry, plot, |id| map.tile(id).cloned())
                        .unwrap_or_else(|| vec![0, 1, 2]);
                    items.extend(axes.into_iter().map(|axis| Production::Wonder {
                        kind: kind.clone(),
                        plot,
                        layout: WonderLayout::Bridge { axis },
                    }));
                } else {
                    let layout = if bridge {
                        facts.wonder_sites[&plot].layout.clone()
                    } else {
                        WonderLayout::SinglePlot
                    };
                    items.push(Production::Wonder {
                        kind: kind.clone(),
                        plot,
                        layout,
                    });
                }
            }
        }
        for (id, d) in &map.districts {
            if d.city == *city && d.pillaged {
                items.push(Production::Repair(crate::tactics::RepairTarget::District(
                    *id,
                )));
            }
        }
        for (id, d) in &map.districts {
            if d.city == *city
                && let Some(buildings) = d.buildings
            {
                for building in buildings.pillaged() {
                    items.push(Production::Repair(crate::tactics::RepairTarget::Building {
                        district: *id,
                        building: building.clone(),
                    }));
                }
            }
        }
        let edit_queue = |edit| Command::EditProductionQueue { city: *city, edit };
        let queue = &c.production_bank.queue;
        let mut queue_edits = Vec::new();
        if c.production.is_some() {
            queue_edits.push(edit_queue(QueueEdit::RemoveActive));
        }
        for index in 0..queue.len() as u8 {
            queue_edits.push(edit_queue(QueueEdit::Remove { index }));
            let item = &queue[usize::from(index)];
            if can_swap_active(rules, c, item)
                && let Ok(assessment) =
                    eligibility(&context, item, AcquisitionMethod::QueuePromotion, None)
                && assessment.uncertain.is_none()
            {
                queue_edits.push(edit_queue(QueueEdit::SwapActive { index }));
            }
            for to in 0..queue.len() as u8 {
                if to != index {
                    queue_edits.push(edit_queue(QueueEdit::Move { from: index, to }));
                }
            }
        }
        if c.production.is_none()
            && let Some(head) = queue.first()
            && let Ok(assessment) =
                eligibility(&context, head, AcquisitionMethod::QueuePromotion, None)
            && assessment.uncertain.is_none()
        {
            queue_edits.push(edit_queue(QueueEdit::Retry));
        }
        let starting = c.production.is_none() && queue.is_empty();
        let retained = cf.resource_retained_percent.unwrap_or(100);
        for (item, definition) in non_spatial_items
            .iter()
            .map(|(item, definition)| (item, definition))
            .chain(items.iter().map(|item| (item, &CatalogDefinition::Other)))
        {
            // Funding depends on the rank and resource discount. Share the
            // undiscounted result across cities, and share other results only
            // across methods for this city and order.
            let local_successors = OnceCell::new();
            let eligible_candidate = match (item, definition) {
                (
                    Production::Unit(order),
                    CatalogDefinition::Unit {
                        definition,
                        successors: shared_successors,
                    },
                ) => {
                    let recruitment = cf.unit_recruitment.get(order);
                    if recruitment.is_some_and(Result::is_err) {
                        continue;
                    }
                    Some(EligibleCandidate::Unit(ObservedUnit {
                        def: definition,
                        recruitment,
                        successors: if retained == 100 && !cf.has_military_academy {
                            shared_successors
                        } else {
                            &local_successors
                        },
                    }))
                }
                (_, CatalogDefinition::Building(building)) => {
                    Some(EligibleCandidate::Building(*building))
                }
                (_, CatalogDefinition::Project(definition)) => {
                    Some(EligibleCandidate::Project(definition))
                }
                _ => None,
            };
            let spatial = spatial_site(item).is_some();
            let can_append = check_append(rules, c, item).is_ok();
            let append_order = || edit_queue(QueueEdit::Append { item: item.clone() });
            if can_append
                && !starting
                && !spatial
                && let Ok(assessment) =
                    eligibility(&context, item, AcquisitionMethod::Queue, eligible_candidate)
            {
                if let Some(reason) = assessment.uncertain {
                    out.push(Family {
                        availability: Availability::Conditional { reason },
                        resolves: Vec::new(),
                        choices: ActionFamily::Base(vec![append_order()]),
                    });
                } else {
                    queue_edits.push(append_order());
                }
            }
            let purchases = match item {
                Production::District { .. } => {
                    [cf.district_purchase.map(|terms| terms.currency), None]
                }
                Production::Unit(_) | Production::Building(_) => {
                    let prices = item_key(item).and_then(|key| cf.prices.get(&key));
                    // Keep both currencies when the quote is missing. Eligibility
                    // marks those choices conditional if all other checks pass.
                    [
                        prices
                            .is_none_or(|p| p.gold.is_some_and(|cost| cost <= o.player.gold))
                            .then_some(Currency::Gold),
                        prices
                            .is_none_or(|p| p.faith.is_some_and(|cost| cost <= o.player.faith))
                            .then_some(Currency::Faith),
                    ]
                }
                _ => [None, None],
            };
            let methods = std::iter::once(AcquisitionMethod::Selection).chain(
                purchases
                    .into_iter()
                    .flatten()
                    .map(|currency| AcquisitionMethod::Purchase {
                        faith: currency == Currency::Faith,
                    }),
            );
            for method in methods {
                if matches!(method, AcquisitionMethod::Selection)
                    && (c.production.as_ref() == Some(item)
                        || check_direct_selection(rules, c, item).is_err())
                {
                    continue;
                }
                let Ok(assessment) = eligibility(&context, item, method, eligible_candidate) else {
                    continue;
                };
                let mut uncertain = assessment.uncertain;
                let command = match method {
                    AcquisitionMethod::Selection => Command::SetProduction {
                        city: *city,
                        production: item.clone(),
                    },
                    AcquisitionMethod::Production
                    | AcquisitionMethod::UpdatingUnit
                    | AcquisitionMethod::Queue
                    | AcquisitionMethod::QueuePromotion => {
                        unreachable!("handled outside the selection and purchase choices")
                    }
                    AcquisitionMethod::Purchase { faith } => {
                        let budget = if faith { o.player.faith } else { o.player.gold };
                        if assessment
                            .district_purchase
                            .is_some_and(|plan| plan.currency_cost > budget)
                        {
                            continue;
                        }
                        if let Production::Unit(key) = item {
                            match recruitment_deployment(
                                rules,
                                c,
                                key.as_str(),
                                &cf.air_deployment_plots,
                                &map,
                                &occupants,
                            ) {
                                Check::No => continue,
                                Check::Unknown => {
                                    uncertain.get_or_insert(
                                        "unit deployment depends on stale or unknown plots".into(),
                                    );
                                }
                                Check::Yes => {}
                            }
                        }
                        Command::Purchase {
                            city: *city,
                            item: item.clone(),
                            currency: if faith {
                                Currency::Faith
                            } else {
                                Currency::Gold
                            },
                        }
                    }
                };
                let resolves = if matches!(command, Command::SetProduction { .. })
                    && o.pending_obligations
                        .contains(&Obligation::Production(*city))
                {
                    vec![Obligation::Production(*city)]
                } else {
                    Vec::new()
                };
                let mut choices = vec![command];
                if matches!(method, AcquisitionMethod::Selection)
                    && can_append
                    && (starting || spatial)
                {
                    if !starting && uncertain.is_none() && !assessment.dam_river_unconfirmed {
                        queue_edits.push(append_order());
                    } else {
                        choices.push(append_order());
                    }
                }
                out.push(Family {
                    availability: match uncertain {
                        Some(reason) if spatial => Availability::Unconfirmed { reason },
                        Some(reason) => Availability::Conditional { reason },
                        None if assessment.dam_river_unconfirmed => Availability::Conditional {
                            reason: DAM_RIVER_UNCONFIRMED.into(),
                        },
                        None => Availability::Known,
                    },
                    resolves,
                    choices: ActionFamily::Base(choices),
                });
            }
        }
        if !queue_edits.is_empty() {
            out.push(Family {
                availability: Availability::Known,
                resolves: Vec::new(),
                choices: ActionFamily::Base(queue_edits),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::Simulator,
        research::membership::Domains,
        resources::ResourceTypeNames,
        rules::{
            DecisionRules, compiled_buildings::BuildingNames, compiled_projects::ProjectNames,
            compiled_units::UnitTypeNames,
        },
        setup::{GameConfig, StartEra, new_game},
    };
    use std::sync::Arc;

    #[test]
    fn managed_building_construction_matches_named_and_foreign_inventories() {
        let mut rules = Ruleset::stock();
        let extension = "custom_monument_extension";
        rules.buildings.insert(
            extension.into(),
            BuildingDef {
                district: "city_center".into(),
                cost: 6_000,
                prerequisite_building: Some("monument".into()),
                ..BuildingDef::default()
            },
        );
        let game = new_game(&rules, GameConfig::default()).unwrap();
        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        let actor = sim.game.active_player;
        let founding = sim
            .decision()
            .legal_commands
            .into_iter()
            .find(|command| matches!(command, Command::FoundCity { .. }))
            .unwrap();
        sim.decision_session().execute(actor, founding).unwrap();
        let city = sim.game.players.get(actor).unwrap().capital.unwrap();
        let district = sim.game.cities.get(city).unwrap().districts[0];
        let mut foreign_rules = (*sim.rules).clone();
        foreign_rules
            .buildings
            .insert("aaa_foreign_building".into(), BuildingDef::default());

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

            let rules = &sim.rules;
            let expected = crate::visibility::observe_with_rules(rules, &named, actor).unwrap();
            let expected = observed_production_options(rules, &expected);
            let snapshot = serde_json::to_vec(&named).unwrap();

            let includes = |command| {
                expected.iter().any(|family| {
                    matches!(&family.choices, ActionFamily::Base(commands) if commands.contains(&command))
                })
            };
            let build = |key: &str| Command::SetProduction {
                city,
                production: Production::Building(key.into()),
            };
            assert_eq!(includes(build("monument")), status.is_none());
            assert_eq!(
                includes(build(extension)),
                status == Some(BuildingStatus::Intact)
            );
            assert_eq!(
                includes(Command::SetProduction {
                    city,
                    production: Production::Repair(crate::tactics::RepairTarget::Building {
                        district,
                        building: "monument".into(),
                    }),
                }),
                status == Some(BuildingStatus::Pillaged)
            );

            let mut bound = named.clone();
            let names = bound.bind_building_types(rules);
            let compiled = DecisionRules::new(
                rules,
                bound.bind_district_types(rules),
                UnitTypeNames::new(rules),
                Domains::new(rules),
                ResourceTypeNames::new(rules),
                names,
                ProjectNames::new(rules),
            );
            let mut foreign = named.clone();
            foreign.bind_building_types(&foreign_rules);
            for game in [&named, &bound, &foreign] {
                assert_eq!(serde_json::to_vec(game).unwrap(), snapshot);
                let mut observed =
                    crate::visibility::observe_with_rules(rules, game, actor).unwrap();
                let air_access = crate::air::BaseAccessIndex::new(rules, game, actor);
                let catalog = ConstructionCatalog::new(&compiled);
                observed.construction = Some(observe_decision_facts(
                    rules,
                    game,
                    &air_access,
                    &observed,
                    Some(&catalog),
                ));
                assert_eq!(
                    serde_json::to_vec(&observed_production_options_with_catalog(
                        rules,
                        &observed,
                        Some(&catalog),
                    ))
                    .unwrap(),
                    serde_json::to_vec(&expected).unwrap()
                );
            }
        }
    }

    #[test]
    fn decision_facts_keep_local_orders_and_observed_resource_unlocks() {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(&rules, GameConfig::default()).unwrap();
        let mut sim = Simulator::new(rules, game).unwrap();
        let actor = sim.game.active_player;
        let founding = sim
            .decision()
            .legal_commands
            .into_iter()
            .find(|c| matches!(c, Command::FoundCity { .. }))
            .unwrap();
        sim.execute(actor, founding).unwrap();
        let player = sim.game.players.get(actor).unwrap();
        let city = player.capital.unwrap();
        assert!(!player.resources.contains_key("silk"));

        let active = UnitOrder::new("swordsman", UnitFormation::CorpsOrFleet);
        let c = sim.game.cities.get_mut(city).unwrap();
        c.production = Some(Production::Unit(active.clone()));
        c.production_bank.queue = vec![
            Production::Building("shipyard".into()),
            Production::Project("launch_moon_landing".into()),
        ];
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

        let resource_names = sim.game.bind_resource_types(rules);
        let compare = |game: &Game| {
            let full = crate::visibility::observe_with_rules(rules, game, actor).unwrap();
            assert!(full.player.resources["silk"] > 0);
            let options = observed_production_options(rules, &full);
            let mut selective = full;
            let air_access = crate::air::BaseAccessIndex::new(rules, game, actor);
            let compiled = DecisionRules::new(
                rules,
                crate::rules::compiled_districts::DistrictTypeNames::new(rules),
                UnitTypeNames::new(rules),
                Domains::new(rules),
                Arc::clone(&resource_names),
                BuildingNames::new(rules),
                ProjectNames::new(rules),
            );
            let catalog = ConstructionCatalog::new(&compiled);
            selective.construction = Some(observe_decision_facts(
                rules,
                game,
                &air_access,
                &selective,
                Some(&catalog),
            ));
            assert_eq!(
                serde_json::to_vec(&observed_production_options_with_catalog(
                    rules,
                    &selective,
                    Some(&catalog),
                ))
                .unwrap(),
                serde_json::to_vec(&options).unwrap()
            );
            (
                selective
                    .construction
                    .unwrap()
                    .cities
                    .remove(&city)
                    .unwrap(),
                options,
            )
        };
        let (facts, _) = compare(&sim.game);
        assert!(facts.unit_recruitment.contains_key(&active));
        assert!(
            !facts
                .unit_recruitment
                .contains_key(&UnitOrder::from("swordsman"))
        );
        assert!(facts.building_restrictions.contains_key("shipyard"));
        assert!(!facts.building_restrictions.contains_key("factory"));
        assert!(
            facts
                .project_restrictions
                .contains_key("launch_moon_landing")
        );
        assert!(
            !facts
                .project_restrictions
                .contains_key("launch_mars_colony")
        );

        let c = sim.game.cities.get_mut(city).unwrap();
        c.production = None;
        let (_, options) = compare(&sim.game);
        let builder = Production::Unit("builder".into());
        let available = |families: &[Family], command| {
            families.iter().any(|family| {
                family.availability == Availability::Known
                    && matches!(&family.choices, ActionFamily::Base(commands) if commands.contains(&command))
            })
        };
        assert!(available(
            &options,
            Command::SetProduction {
                city,
                production: builder.clone()
            }
        ));
        assert!(!available(
            &options,
            Command::SetProduction {
                city,
                production: Production::Unit("warrior".into())
            }
        ));
        sim.game.cities.get_mut(city).unwrap().production_bank.queue = vec![builder];
        let (_, options) = compare(&sim.game);
        assert!(available(
            &options,
            Command::EditProductionQueue {
                city,
                edit: crate::production::QueueEdit::Retry
            }
        ));
    }

    #[test]
    fn compiled_resource_prerequisites_preserve_ordered_custom_actions() {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(&rules, GameConfig::default()).unwrap();
        let mut sim = Simulator::new(rules, game).unwrap();
        let actor = sim.game.active_player;
        let founding = sim
            .decision()
            .legal_commands
            .into_iter()
            .find(|command| matches!(command, Command::FoundCity { .. }))
            .unwrap();
        sim.execute(actor, founding).unwrap();
        let city = sim.game.players.get(actor).unwrap().capital.unwrap();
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
            crate::rules::compiled_districts::DistrictTypeNames::new(rules),
            UnitTypeNames::new(rules),
            Domains::new(rules),
            resource_names,
            BuildingNames::new(rules),
            ProjectNames::new(rules),
        );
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

            let authored = crate::visibility::observe_with_rules(rules, &sim.game, actor).unwrap();
            assert_eq!(
                super::super::has_resource(&authored.player, "silk"),
                connected_silk
            );
            let expected = observed_production_options(rules, &authored);
            let air_access = crate::air::BaseAccessIndex::new(rules, &sim.game, actor);
            let catalog = ConstructionCatalog::new(&compiled);
            let mut managed = authored;
            managed.construction = Some(observe_decision_facts(
                rules,
                &sim.game,
                &air_access,
                &managed,
                Some(&catalog),
            ));
            let actual = observed_production_options_with_catalog(rules, &managed, Some(&catalog));
            assert_eq!(
                serde_json::to_vec(&actual).unwrap(),
                serde_json::to_vec(&expected).unwrap()
            );

            let city_facts = &managed.construction.as_ref().unwrap().cities[&city];
            let includes = |production| {
                let command = Command::SetProduction { city, production };
                actual.iter().any(|family| {
                    matches!(&family.choices, ActionFamily::Base(commands) if commands.contains(&command))
                })
            };
            assert_eq!(includes(Production::Unit("scout".into())), connected_silk);
            assert_eq!(
                city_facts
                    .unit_recruitment
                    .contains_key(&UnitOrder::from("scout")),
                connected_silk
            );
            let has_iron = iron.is_some_and(|stock| stock > 0);
            assert_eq!(includes(Production::Building("monument".into())), has_iron);
            assert_eq!(
                city_facts.building_restrictions.contains_key("monument"),
                has_iron
            );
            let has_permit = custom_stock.is_some_and(|stock| stock > 0);
            assert_eq!(includes(Production::Project(project.into())), has_permit);
            assert_eq!(
                city_facts.project_restrictions.contains_key(project),
                has_permit
            );
        }
    }

    #[test]
    fn district_discovery_preserves_placed_order_and_city_limits() {
        let rules = Ruleset::stock();
        let game = new_game(&rules, GameConfig::default()).unwrap();
        let player = game.players.get(game.active_player).unwrap();
        let content = ContentAccess::indexed(&rules, player);
        let compiled = CompiledDistricts::new(&rules, None);
        let catalog = DistrictDiscovery::new(&content, &compiled);
        let mut map = truth_map(&game);
        let city = CityId(0);
        let plot = PlotId(5);
        let district = |city, kind, construction| DistrictFacts {
            layout: &DistrictLayout::SinglePlot,
            construction,
            construction_cost: None,
            city,
            kind,
            installed_kind: compiled.resolve(kind),
            pillaged: false,
            buildings: None,
            plot,
        };
        map.districts = BTreeMap::from([
            (
                DistrictId(4),
                district(city, "campus", ConstructionStatus::Placed),
            ),
            (
                DistrictId(2),
                district(city, "campus", ConstructionStatus::Placed),
            ),
            (
                DistrictId(1),
                district(city, "campus", ConstructionStatus::Complete),
            ),
            (
                DistrictId(3),
                district(city, "seowon", ConstructionStatus::Complete),
            ),
            (
                DistrictId(0),
                district(CityId(1), "campus", ConstructionStatus::Placed),
            ),
        ]);
        let discovery = CityDistrictDiscovery::new(&catalog, &rules, &map, city, &compiled);
        assert_eq!(
            discovery.placed,
            BTreeMap::from([((plot, compiled.resolve("campus").unwrap()), DistrictId(2))])
        );
        assert_eq!(discovery.present_families, BTreeSet::from(["campus"]));
        assert_eq!(discovery.specialty_count, 4);
    }

    #[test]
    fn observed_purchases_preserve_missing_quotes_and_currency_order() {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(&rules, GameConfig::default()).unwrap();
        let mut sim = Simulator::new(rules.clone(), game).unwrap();
        let actor = sim.game.active_player;
        let founding = sim
            .decision()
            .legal_commands
            .into_iter()
            .find(|c| matches!(c, Command::FoundCity { .. }))
            .unwrap();
        sim.execute(actor, founding).unwrap();
        let mut observed = crate::visibility::observe_with_rules(&rules, &sim.game, actor).unwrap();
        observed.player.gold = 50;
        observed.player.faith = 10;
        let city = observed.player.capital.unwrap();
        let order = UnitOrder::from("builder");
        let key = PurchaseItem::Unit(order.clone());
        let options = |observed: &Observation| {
            observed_production_options(&rules, observed)
                .into_iter()
                .filter_map(|family| {
                    let ActionFamily::Base(commands) = family.choices else {
                        return None;
                    };
                    match commands.as_slice() {
                        [
                            Command::Purchase {
                                item: Production::Unit(unit),
                                currency,
                                ..
                            },
                        ] if *unit == order => Some((*currency, family.availability)),
                        _ => None,
                    }
                })
                .collect::<Vec<_>>()
        };
        let set_prices = |observed: &mut Observation, gold, faith| {
            observed
                .construction
                .as_mut()
                .unwrap()
                .cities
                .get_mut(&city)
                .unwrap()
                .prices
                .insert(key.clone(), PurchasePrices { gold, faith });
        };
        set_prices(&mut observed, Some(51), None);
        assert!(options(&observed).is_empty());
        set_prices(&mut observed, Some(50), Some(10));
        assert_eq!(
            options(&observed),
            vec![
                (Currency::Gold, Availability::Known),
                (Currency::Faith, Availability::Known)
            ]
        );
        observed
            .construction
            .as_mut()
            .unwrap()
            .cities
            .get_mut(&city)
            .unwrap()
            .prices
            .remove(&key);
        let conditional = Availability::Conditional {
            reason: "purchase price unavailable".into(),
        };
        assert_eq!(
            options(&observed),
            vec![
                (Currency::Gold, conditional.clone()),
                (Currency::Faith, conditional)
            ]
        );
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
