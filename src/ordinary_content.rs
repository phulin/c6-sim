//! Independently authored public-documentation rules; approximate simulation, not native parity.
use crate::{ids::*, model::*, rules::*, yields::Yields};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
mod buildings;
mod effects;
pub use buildings::*;
mod events;
mod infrastructure;
mod policies;
mod wonders;
pub use effects::*;
pub use events::*;
pub use infrastructure::*;
pub use policies::{policy_rule, policy_rules};
pub use wonders::{wonder_allowed, wonder_rule, wonder_rules};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TradeScope {
    All,
    Domestic,
    International,
    Ally,
    AllyOrSuzerain,
    CityState,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CityCondition {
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
    District(&'static str),
    NoDistrict(&'static str),
    Building(&'static str),
    BuildingEither(&'static str, &'static str),
    ForeignContinent,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProductionSelector {
    Unit(&'static str),
    Classes(&'static [UnitClass], Era),
    Military,
    Naval(Era),
    AircraftAndCarriers,
    DefensiveBuildings,
    DistrictsAndBuildings(&'static [&'static str]),
    Districts(&'static [&'static str]),
    NonSpecialtyDistricts,
    Wonders(Era, Era),
    Projects,
    SpaceProjectsWithInfrastructure,
    Nuclear,
    AllUnitsExceptRockBands,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyEffect {
    CannotHealOutsideTerritory,
    UnitProductionCostPercent(i32),
    TradePlunderYieldPercent(i32),
    TradeYieldPercent {
        scope: TradeScope,
        percent: i32,
    },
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
    ClassCombat(&'static [UnitClass], i32),
    CityYields(CityCondition, Yields),
    CityYieldPercent(CityCondition, Yields),
    Housing(CityCondition, i32),
    Amenities(CityCondition, i32),
    Loyalty(CityCondition, i32),
    Growth(CityCondition, i32),
    Production(ProductionSelector, i32),
    Adjacency(&'static str, i32),
    BuildingYieldPercent(&'static str, Yields),
    BuildingYields(&'static [&'static str], Yields),
    ImprovementYields(&'static str, Yields),
    TradeYields {
        scope: TradeScope,
        origin: Yields,
        destination: Yields,
    },
    TradeResourceGold(i32),
    TradeDestinationDistrictGold(i32),
    AlliancePoints(i32),
    TraderImmune,
    UnitMaintenanceReduction(i32),
    CombatMaintenance(i32),
    UpgradeGoldDiscount(i32),
    UpgradeResourceDiscount(i32),
    PlotPurchaseDiscount(i32),
    BuilderCharges(u32),
    Combat(CombatCondition, i32),
    CityDefense(i32),
    CityRanged(i32),
    Experience {
        class: Option<UnitClass>,
        percent: i32,
    },
    InjuryPenaltyReduction(i32),
    MovementFriendly(i32),
    MovementEnemy(i32),
    MovementClass(UnitClass, i32),
    MovementUnit(&'static str, i32),
    Healing(i32),
    WarWeariness(i32),
    HomeWarWearinessImmune,
    GreatPeople {
        class: crate::culture::Class,
        flat: i32,
        building: Option<&'static str>,
    },
    GreatPeoplePercent(i32),
    ResourceAccumulation(&'static [&'static str], i32),
    Influence(i32),
    NoInfluence,
    FirstEnvoyDouble,
    DifferentGovernmentEnvoyDouble,
    OpenCityStates,
    SuzerainYields(Yields),
    SuzerainYieldPercent(Yields),
    EnvoyGold(i32),
    SpyOffense(i32),
    SpyDefense(i32),
    SpyTimePercent(i32),
    ExtraUndetectedTechBoost,
    AllSpyPromotions,
    AllRockBandPromotions,
    BlockForeignRockBands,
    Tourism(TourismSource, i32),
    Favor(i32),
    FavorPerBuilding(&'static str, i32),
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
    LegacyGovernment(&'static str),
}
#[derive(Clone, Debug)]
pub struct PolicyRule {
    pub key: &'static str,
    pub name: &'static str,
    pub slot: PolicySlot,
    pub civic: Option<&'static str>,
    pub government: Option<&'static str>,
    pub min_era: Era,
    pub max_era: Era,
    pub dark_age: bool,
    pub golden_age: bool,
    pub dramatic_age_only: bool,
    pub obsolete_by: &'static [&'static str],
    pub effects: Vec<PolicyEffect>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WonderPlacement {
    FeatureEither(Feature, Feature),
    GrasslandOrPlains,
    Mountain,
    Lake,
    AdjacentLand,
    AdjacentCapital,
    AdjacentBuildingEither(&'static str, &'static str),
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
    AdjacentDistrict(&'static str),
    AdjacentBuilding(&'static str),
    AdjacentResource(&'static str),
    AdjacentImprovement(&'static str),
    Feature(Feature),
    Terrain(Terrain),
    TundraOrSnow,
    NotTundraSnow,
    ContinentDifferent,
    AdjacentTwoHarbors,
    Canal,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WonderEffect {
    ForeignScientistBoost,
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
        improvement: Option<&'static str>,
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
    Resource(&'static str, i32),
    ImprovementAmenities {
        radius: u32,
        kinds: &'static [&'static str],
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
    UnitProduction {
        class: UnitClass,
        percent: i32,
    },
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WonderGrant {
    ReligiousUnit(&'static str, u32),
    Unit(&'static str, u32),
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
#[derive(Clone, Debug)]
pub struct WonderRule {
    pub key: &'static str,
    pub name: &'static str,
    pub cost: i32,
    pub technology: Option<&'static str>,
    pub civic: Option<&'static str>,
    pub placement: Vec<WonderPlacement>,
    pub yields: Yields,
    pub housing: i32,
    pub amenities: i32,
    pub effects: Vec<WonderEffect>,
    pub grants: Vec<WonderGrant>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub completed_wonder_grants: BTreeSet<Key>,
    pub government_building_titles: BTreeSet<(CityId, Key)>,
    pub pending_units: Vec<PendingUnitGrant>,
    pub pyramids_charged_units: BTreeSet<UnitId>,
    pub capture_production_until: std::collections::BTreeMap<PlayerId, u32>,
    pub legacy_cards: std::collections::BTreeMap<PlayerId, BTreeSet<String>>,
}

pub fn install_rules(rules: &mut Ruleset) {
    policies::install(rules);
    wonders::install(rules);
    infrastructure::install(rules);
}
pub fn policy_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    key: &str,
) -> Result<(), String> {
    let p = game.players.get(actor).ok_or("unknown policy player")?;
    let Some(card) = policy_rule(key) else {
        return if rules.policies.contains_key(key) {
            Ok(())
        } else {
            Err("unknown policy".into())
        };
    };
    if p.era < card.min_era || p.era > card.max_era {
        return Err("policy outside era range".into());
    }
    if card.dark_age
        && !game
            .systems
            .environment
            .eras
            .get(&actor)
            .is_some_and(|e| e.age == crate::environment::Age::Dark)
    {
        return Err("policy requires a Dark Age".into());
    }
    if card.dramatic_age_only {
        return Err("policy requires the unsupported Dramatic Ages mode".into());
    }
    if card.golden_age {
        return Err("Golden Age cards are dedication effects, not slottable policies".into());
    }
    if card.civic.is_some_and(|k| !p.civics.contains(k)) {
        return Err("policy civic locked".into());
    }
    if card.government.is_some_and(|k| p.government != k) {
        return Err("policy requires its government".into());
    }
    if card
        .obsolete_by
        .iter()
        .filter_map(|k| policy_rule(k))
        .any(|c| c.civic.is_some_and(|k| p.civics.contains(k)))
    {
        return Err("policy is obsolete".into());
    }
    if let Some(PolicyEffect::LegacyGovernment(government)) = card
        .effects
        .iter()
        .find(|e| matches!(e, PolicyEffect::LegacyGovernment(_)))
        && (p.government == *government
            || !game
                .systems
                .ordinary_content
                .legacy_cards
                .get(&actor)
                .is_some_and(|s| s.contains(key)))
    {
        return Err("legacy policy has not been earned by government building".into());
    }
    Ok(())
}
pub fn active_policy_effects(
    game: &Game,
    actor: PlayerId,
) -> impl Iterator<Item = PolicyEffect> + '_ {
    game.players
        .get(actor)
        .into_iter()
        .flat_map(|p| p.policies.iter())
        .filter_map(|k| policy_rule(k))
        .flat_map(|p| p.effects)
}
