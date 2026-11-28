//! Independently authored public-documentation rules; approximate simulation, not native parity.
use crate::model::DistrictKind;
use crate::{ids::*, model::*, rules::*, yields::Yields};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
mod buildings;
mod effects;
mod eligibility;
pub use buildings::*;
pub use eligibility::*;
mod events;
mod infrastructure;
mod policies;
mod wonders;
pub use effects::*;
pub use events::*;
pub use infrastructure::*;
pub(crate) use policies::public_transportation_yield_rules;
pub use wonders::wonder_allowed;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TradeScope {
    All,
    Domestic,
    International,
    Ally,
    AllyOrSuzerain,
    CityState,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CityCondition<K = Key> {
    /// Any operational placed district except the City Center; includes non-specialty districts.
    DistrictPresent,
    All,
    Capital,
    SpecialtyDistricts(u32),
    PopulationAtLeast(u32),
    PopulationAtMost(u32),
    Garrison,
    Governor,
    EstablishedGovernor,
    GovernorPromotions(u32),
    NoEstablishedGovernor,
    District(DistrictKind),
    NoDistrict(DistrictKind),
    Building(K),
    BuildingEither(K, K),
    ForeignContinent,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProductionSelector {
    Unit(Key),
    Classes(Vec<UnitClass>, Era),
    ClassesBetween(Vec<UnitClass>, Era, Era),
    Military,
    Naval(Era),
    AircraftAndCarriers,
    DefensiveBuildings,
    DistrictsAndBuildings(Vec<DistrictKind>),
    Districts(Vec<DistrictKind>),
    NonSpecialtyDistricts,
    Wonders(Era, Era),
    Projects,
    SpaceProjectsWithInfrastructure,
    Nuclear,
    AllUnitsExceptRockBands,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CombatCondition {
    MeleeAttack,
    All,
    Barbarians,
    FriendlyTerritory,
    HomeOrAdjacent,
    OtherReligion,
    EnemyEraAtLeast(Era),
    Cities,
    Units,
    ReligiousFriendly,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TourismSource {
    Relics,
    SeasideResorts,
    ArtAndArtifacts,
    Music,
    NationalParks,
    Wonders,
    ConcertsAtPeace,
    TradePartners,
    Incoming,
    Improvements,
    /// Tourism from Relics and Holy Cities.
    Religious,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PolicyEffect {
    CannotHealOutsideTerritory,
    UnitProductionCostPercent(i32),
    /// Legacy Trade Route-only percentage, also used by Letters of Marque.
    TradePlunderYieldPercent(i32),
    TradeYieldPercent {
        scope: TradeScope,
        percent: i32,
    },
    /// Legacy serialized tile pillage percentage, optionally also applied to Trade Routes.
    PillageYieldPercent {
        percent: i32,
        trade_routes: bool,
    },
    ReligiousCombatStrength(i32),
    NuclearMaintenanceDiscount(i32),
    CulturePerSpecialtyDistrict(i32),
    KillEarlierEraGoldPercent(i32),
    GovernorCitizenYields(Yields),
    GovernmentBuildingYields(Yields),
    WallHousing(i32),
    /// Legacy serialized class filter for ordinary combat strength.
    ClassCombat(Vec<UnitClass>, i32),
    CityYields(CityCondition, Yields),
    /// Conditional city yield adjustments, including additions per qualifying district.
    CityYieldModifier(crate::modifier::Rule),
    CityYieldPercent(CityCondition, Yields),
    Housing(CityCondition, i32),
    Amenities(CityCondition, i32),
    Loyalty(CityCondition, i32),
    Growth(CityCondition, i32),
    Production(ProductionSelector, i32),
    UnitProduction(crate::production_rules::UnitProductionModifier),
    WonderProduction(crate::modifier::WonderProductionModifier),
    ItemProduction(crate::modifier::ItemProductionModifier),
    /// Legacy serialized percentage points for the supplied district family.
    Adjacency(DistrictKind, i32),
    DistrictAdjacencyModifier(crate::modifier::DistrictAdjacencyModifier),
    /// Legacy serialized building yield multiplier gated by population and adjacency.
    BuildingYieldPercent(DistrictKind, Yields),
    /// A conditional percentage adjustment scoped to buildings in a district family.
    BuildingYieldModifier(crate::modifier::BuildingYieldModifier),
    BuildingYields(Vec<Key>, Yields),
    /// Legacy serialized additive yields for an operating improvement.
    ImprovementYields(Key, Yields),
    TradeYields {
        scope: TradeScope,
        origin: Yields,
        destination: Yields,
    },
    /// Legacy serialized international Gold per connected Luxury or Strategic deposit.
    TradeResourceGold(i32),
    /// Additive Gold paid to the origin per matching resource deposit.
    TradeResourceModifier(crate::modifier::Rule),
    TradeDestinationDistrictGold(i32),
    AlliancePoints(i32),
    TraderImmune,
    /// Legacy serialized Gold maintenance reduction for every owned unit.
    UnitMaintenanceReduction(i32),
    /// Legacy serialized Gold maintenance surcharge for owned military combat units.
    CombatMaintenance(i32),
    /// Flat Gold maintenance adjustments applied per eligible owned unit.
    UnitGoldMaintenanceModifier(crate::modifier::Rule),
    /// Legacy serialized discount on the Gold fee for an owned unit upgrade.
    UpgradeGoldDiscount(i32),
    /// Legacy serialized discount on the strategic resource fee for an owned unit upgrade.
    UpgradeResourceDiscount(i32),
    UpgradeCostModifier(crate::modifier::UpgradeCostModifier),
    /// Legacy serialized discount on the Gold fee for a border tile purchase.
    PlotPurchaseDiscount(i32),
    TilePurchaseCostModifier(crate::modifier::TilePurchaseCostModifier),
    /// Legacy serialized build-charge bonus for Production and Purchase.
    BuilderCharges(u32),
    BuilderAcquisitionModifier(crate::modifier::Rule),
    /// Legacy serialized combat predicate, including theological combat.
    Combat(CombatCondition, i32),
    /// Legacy serialized flat City Defense Strength.
    CityDefense(i32),
    /// Legacy serialized flat City Ranged Strike Strength.
    CityRanged(i32),
    Experience {
        class: Option<UnitClass>,
        percent: i32,
    },
    InjuryPenaltyReduction(i32),
    NaturalWonderDiscoveryExperiencePercent(i32),
    /// Legacy serialized activation Movement in territory of the unit's owner.
    MovementFriendly(i32),
    /// Legacy serialized activation Movement in territory of a wartime opponent.
    MovementEnemy(i32),
    MovementClass(UnitClass, i32),
    MovementUnit(Key, i32),
    /// Movement allowance for standalone Great People of this class.
    MovementGreatPerson(crate::culture::Class, i32),
    Healing(i32),
    WarWeariness(i32),
    HomeWarWearinessImmune,
    /// Legacy serialized flat points per turn, optionally per operating building family.
    GreatPeople {
        class: crate::culture::Class,
        flat: i32,
        building: Option<Key>,
    },
    /// Recurring class-specific points paid to the policy owner.
    GreatPersonPointModifier(crate::modifier::GreatPersonPointModifier),
    GreatPeoplePercent(i32),
    /// Legacy serialized flat bonus per connected deposit, including covered sites.
    ResourceAccumulation(Vec<Key>, i32),
    Influence(i32),
    NoInfluence,
    FirstEnvoyDouble,
    DifferentGovernmentEnvoyDouble,
    OpenCityStates,
    /// Recurring yield adjustments paid once to the policy owner per counted input.
    NationalYieldModifier(crate::modifier::NationalYieldModifier),
    /// Legacy serialized suzerainty yields, including capital-local Food and Production.
    SuzerainYields(Yields),
    /// Legacy serialized suzerainty rates. Only Science and Culture are national.
    SuzerainYieldPercent(Yields),
    /// Legacy serialized Gold per assigned Envoy.
    EnvoyGold(i32),
    /// Legacy serialized rank and duration adjustments scoped by their effect.
    SpyOffense(i32),
    SpyDefense(i32),
    SpyTimePercent(i32),
    SpyOperationModifier(crate::modifier::SpyOperationModifier),
    ExtraUndetectedTechBoost,
    AllSpyPromotions,
    AllRockBandPromotions,
    BlockForeignRockBands,
    /// Legacy serialized percentage, with its scope implied by the source.
    Tourism(TourismSource, i32),
    TourismModifier(crate::modifier::TourismPolicyModifier),
    Favor(i32),
    FavorPerBuilding(Key, i32),
    CongressRefundPercent(i32),
    GovernorLoyaltyPerPromotion(i32),
    GovernorForeignPressure(i32),
    NoSettlers,
    GovernorsDisabled,
    NoGrievanceDecay,
    InquisitionOneCharge,
    ReligiousCharges(u32),
    FaithCivilianPurchase,
    BuilderPurchaseDiscount(i32),
    FaithEntertainmentPurchase,
    IndustrialAdjacencyFood,
    CampusAdjacencyProduction,
    CommercialAdjacencyScience,
    CampusAdjacencyGold,
    PublicTransport,
    ProjectBuildingGreatPeoplePercent(i32),
    ProjectCitizenPressure(i32),
    WonderCulture(i32),
    WonderForeignPressure {
        radius: u32,
        amount: i32,
    },
    FavorFromAlliancesAndSuzerainty(i32),
    SpaceportResourcesAndPower,
    CombatRange(i32),
    /// Conditional adjustments for cities, including yields and combat strength.
    CityModifier(crate::modifier::Rule),
    /// An ordinary combat strength adjustment for the owner's units.
    CombatModifier(crate::modifier::CombatModifier),
    /// A continuous or activation Movement adjustment for the owner's units.
    UnitMovementModifier(crate::modifier::Rule),
    /// Conditional additive plot yields for an operating improvement.
    PlotModifier(crate::modifier::Rule),
    /// A regional city modifier applied once if an operating building is in range.
    RegionalBuildingModifier {
        building: Key,
        rule: crate::modifier::Rule,
    },
    /// A percentage adjustment to yields for a specified pillage or plunder reward.
    PillageRewardModifier(crate::modifier::Operation),
    /// A flat stockpile bonus per eligible domestic Strategic Resource deposit.
    StrategicResourceIncomeModifier(crate::modifier::StrategicResourceIncomeModifier),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WonderPlacement {
    FoundedReligion,
    FeatureEither(Feature, Feature),
    GrasslandOrPlains,
    Mountain,
    Lake,
    AdjacentLand,
    AdjacentCapital,
    AdjacentBuildingEither(Key, Key),
    AdjacentDistrictWithBuilding(DistrictKind, Key),
    Bridge,
    Land,
    Flat,
    Hills,
    Water,
    Coast,
    AdjacentCoast,
    River,
    AdjacentRiver,
    AdjacentMountain,
    AdjacentDistrict(DistrictKind),
    AdjacentBuilding(Key),
    AdjacentResource(Key),
    AdjacentImprovement(Key),
    Feature(Feature),
    Terrain(Terrain),
    TundraOrSnow,
    NotTundraSnow,
    ContinentDifferent,
    AdjacentTwoHarbors,
    Canal,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WonderEffect {
    /// Placement retains this feature rather than clearing it.
    PreserveFeature(Feature),
    ForeignScientistBoost,
    SpreadCharges(u32),
    GuruProximityMovement(i32),
    ReligiousUnitPurchaseDiscount(Key, i32),
    ApostleMartyrPromotion,
    ProphetFoundingSite,
    EngineerChargeGrant,
    LakeYields(Yields),
    LakeAmenities,
    CityAppeal(i32),
    TundraYields(Yields),
    ReligiousTourism(i32),
    SeasideResortTourism(i32),
    EmpireAmenities(i32),
    SnowScienceProduction,
    RegionalFaith {
        radius: u32,
        faith: i32,
    },
    EnvoysPerWonder(u32),
    EraScoreThresholdBonus {
        threshold: i32,
        bonus: i32,
    },
    DuplicateTrainedNaval,
    CityTradeGoldPerDestinationLuxury(i32),
    FavorSuzeraintyPercent(i32),
    GreatWorkSlotsRelics(u32),
    CityTradeIncomingForeign(Yields),
    CityTradeIncoming(Yields),
    CityTradeIncomingDomestic(Yields),
    GovernorForeignContinentPercent(Yields),
    LoyaltyAlways {
        radius: u32,
    },
    FortDefense(i32),
    /// Fortification turns granted when a unit is placed on the wonder's plot.
    GrantFortification(u8),
    MarshAdjacentAppeal(i32),
    CityYields(CityCondition, Yields),
    CityYieldPercent(CityCondition, Yields),
    RegionalYields {
        radius: u32,
        yields: Yields,
        amenities: i32,
        loyalty: i32,
    },
    PlotYields {
        empire: bool,
        terrain: Option<Terrain>,
        feature: Option<Feature>,
        improvement: Option<Key>,
        hills: Option<bool>,
        exclude_floodplains: bool,
        yields: Yields,
    },
    Housing(i32),
    Amenities(i32),
    Growth(i32),
    BuilderCharges(u32),
    TradeCapacity(u32),
    GreatPeople {
        class: crate::culture::Class,
        points: i32,
    },
    PolicySlot(PolicySlot),
    Appeal(i32),
    NavalMovement(i32),
    UnitHealing(i32),
    GreatPersonPatronageDiscount(i32),
    DistrictGreatPeople(i32),
    Tourism(TourismSource, i32),
    GovernorYieldPercent(Yields),
    SuzerainYieldPercent(i32),
    Resource(Key, i32),
    ImprovementAmenities {
        radius: u32,
        kinds: Vec<Key>,
        amount: i32,
    },
    MineQuarryProduction(i32),
    MountainAdjacency,
    Canals,
    PowerYieldPercent(i32),
    RenewablePowerTourism,
    DisasterImmunity,
    CityTradeGoldPerBonus(i32),
    TradeRange(i32),
    CityTradeGold(i32),
    CityTradeDestinationDistrictScience(i32),
    CityTradeDestinationDomesticFaith(i32),
    WonderProduction(i32),
    /// Legacy unit production rate serialized by earlier rulesets.
    UnitProduction {
        class: UnitClass,
        percent: i32,
    },
    UnitProductionModifier(crate::production_rules::UnitProductionModifier),
    ReligiousStrength(i32),
    NoReligiousTourismPenalty,
    ArchaeologistBorders,
    FreePromotions,
    GreatWorkSlots {
        writing: u32,
        art: u32,
        music: u32,
        any: u32,
    },
    ForeignContinentYields(Yields),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WonderGrant {
    ReligiousUnit(Key, u32),
    QueuedReligiousUnit(Key, u32),
    Unit(Key, u32),
    Envoys(u32),
    GovernorTitles(u32),
    DiplomaticVictory(u32),
    Population(u32),
    Housing(i32),
    GoldPercent(i32),
    Technology(u32),
    Civic(u32),
    TechnologyBoosts(Era, Era),
    CivicBoost(Era),
    AllUnitsPromotion,
    ForeignContinentLowerTierBuildings,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub completed_wonder_grants: BTreeSet<Key>,
    /// Authored lifetime title eligibility and old stock records with no source identity.
    pub government_plaza_titles: BTreeSet<(PlayerId, u8)>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub government_plaza_title_sources: BTreeSet<(PlayerId, PlazaTitleSource)>,
    /// Physical Districts that already awarded their adjacent City Center Envoy.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub diplomatic_quarter_envoys: BTreeSet<DistrictId>,
    pub pending_units: Vec<PendingUnitGrant>,
    #[serde(default)]
    pub builder_charged_units: std::collections::BTreeMap<Key, BTreeSet<UnitId>>,
    pub capture_production_until: std::collections::BTreeMap<PlayerId, u32>,
    /// Legacy cards unlocked for each player. Stock teardown can lock them again.
    pub legacy_cards: std::collections::BTreeMap<PlayerId, BTreeSet<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PlazaTitleSource {
    District,
    Building(Key),
}

pub fn install_rules(rules: &mut Ruleset) {
    policies::install(rules);
    wonders::install(rules);
    infrastructure::install(rules);
}

pub fn active_policy_effects<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
) -> impl Iterator<Item = &'a PolicyEffect> + 'a {
    active_policy_definitions(rules, game, actor).flat_map(|(_, policy)| policy.effects.iter())
}

pub(crate) fn active_policy_definitions<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
) -> impl Iterator<Item = (&'a str, &'a PolicyDef)> + 'a {
    eligibility::eligible_policy_definitions(rules, game, actor)
        .map(|(key, policy)| (key.as_str(), policy))
}

/// Trusted Player-only evaluator: callers must prevalidate world-dependent eligibility.
pub(crate) fn player_policy_effects<'a>(
    rules: &'a Ruleset,
    player: &'a Player,
) -> impl Iterator<Item = &'a PolicyEffect> + 'a {
    (!player.in_anarchy() && !player.policies.effects_detached())
        .then(|| player.policies.definitions(&rules.policies))
        .into_iter()
        .flatten()
        .flat_map(|(_, policy)| policy.effects.iter())
}

pub(crate) use wonders::is_lake;

/// Validate only durable Plaza reward facts and physical uniqueness.
pub(crate) fn validate_plaza_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    let state = &game.systems.ordinary_content;
    if state.pending_units.iter().any(|grant| {
        grant.source == UnitGrantSource::AncestralHall
            && (grant.order.as_str() != "builder"
                || grant.order.formation != UnitFormation::Single
                || grant.remaining != 1)
    }) {
        return Err("invalid pending Ancestral Hall Builder grant".into());
    }
    for (actor, slot) in &state.government_plaza_titles {
        if !game.players.contains(*actor) || *slot > 3 {
            return Err("invalid Plaza title eligibility".into());
        }
    }
    for (actor, source) in &state.government_plaza_title_sources {
        let valid_source = match source {
            PlazaTitleSource::District => true,
            PlazaTitleSource::Building(key) => {
                rules.buildings.contains_key(key)
                    && infrastructure_rule(key).is_some_and(|def| def.tier > 0)
            }
        };
        if !crate::government::uses_stock_access(rules)
            || !game.players.contains(*actor)
            || !valid_source
        {
            return Err("invalid Government Plaza title source".into());
        }
    }
    for (actor, cards) in &state.legacy_cards {
        if !game.players.contains(*actor) {
            return Err("unknown legacy card owner".into());
        }
        let mut identities = std::collections::BTreeMap::new();
        for key in cards {
            let identity = rules
                .policies
                .get(key)
                .and_then(|p| p.eligibility.legacy_government.as_ref())
                .ok_or("earned policy is not an installed legacy card")?;
            let tier = rules
                .governments
                .get(identity)
                .ok_or("unknown earned government")?
                .tier;
            if !(1..=3).contains(&tier) {
                return Err("invalid legacy government tier".into());
            }
            if !crate::government::uses_stock_access(rules)
                && identities
                    .insert(tier, identity)
                    .is_some_and(|old| old != identity)
            {
                return Err("invalid multiple legacy identities for government tier".into());
            }
        }
    }
    let mut owners = BTreeSet::new();
    for (_, district) in game.districts.iter() {
        if government_plaza_district(rules, district.kind) {
            let owner = game
                .cities
                .get(district.city)
                .ok_or("unknown Plaza city")?
                .owner;
            if !owners.insert(owner) {
                return Err("multiple Government Plazas for owner".into());
            }
        }
    }
    Ok(())
}
