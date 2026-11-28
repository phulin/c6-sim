//! Conditions are data, never parsed from localized description strings.
use crate::model::ResourceKind;
use super::Historical as H;
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::{
    culture::Class,
    model::Era,
    research::ResearchKind,
    rules::{Ruleset, UnitClass},
};
use std::{cmp::Ordering, sync::LazyLock};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Metric {
    Historical(H),
    Kills(&'static str),
    Victims(&'static str),
    Units(&'static str),
    Buildings(BuildingKind),
    Districts(DistrictKind),
    CompletedDistricts(DistrictKind),
    Improvements(ImprovementKind),
    ImprovementResources(ImprovementKind),
    ResourceImproved(ResourceKind),
    ImprovementOnResource(ImprovementKind, ResourceKind),
    /// Exact stock improvement type, or all ordinary improvements when absent.
    UnpillagedImprovements(Option<ImprovementKind>),
    SpecialtyKinds,
    DistrictsTotal,
    ImprovementsTotal,
    LandCombatUnits,
    CityPopulation,
    MaximumPopulation,
    MetMajors,
    MetCityStates,
    TradeRoutes,
    ForeignTradeRoutes,
    ReligionCities,
    Corps,
    Armies,
    GreatPeople,
    Artifacts,
    Works,
    Parks,
    GovernmentTier,
    GovernmentSlots,
    Policies,
    PowerPlants,
    GreatPeopleClass(Class),
    ClassUnits(UnitClass),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Condition {
    AtLeast(Metric, u32),
    Technology(&'static str),
    Civic(&'static str),
    Pantheon,
    Religion,
    Alliance,
    WorldWonder,
    WonderEraAtLeast(Era),
    CompletedSpecialtyDistrict,
    UniversityByMountain,
    BreathtakingNeighborhood,
    /// Historical construction of an Aerodrome or Airstrip on a foreign continent.
    ForeignContinentAirfield,
    /// Creation of this improvement on the revealed resource, or explicit revelation
    /// of the resource underneath an operating improvement that acquires it.
    ResourceImprovementEvent {
        improvement: ImprovementKind,
        resource: ResourceKind,
    },
    ThemedBuilding,
    All(Vec<Condition>),
    /// No automatic trigger exists. Explicit great-person/spy rewards use their own APIs.
    ExternalOnly(&'static str),
    Unavailable(&'static str),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definition {
    pub key: String,
    pub civic: bool,
    pub condition: Condition,
}

type Entry = (&'static str, Condition);

use ResearchKind::{Civic, Technology};

// The native unit creation callbacks walk the installed Boosts rows in this order.
pub(super) const UNIT_CREATION: &[(ResearchKind, &str)] = &[
    (Civic, "mercenaries"),
    (Civic, "exploration"),
    (Civic, "humanism"),
    (Civic, "mercantilism"),
    (Civic, "scorched_earth"),
    (Civic, "mobilization"),
    (Technology, "shipbuilding"),
    (Technology, "machinery"),
    (Technology, "education"),
    (Technology, "metal_casting"),
    (Technology, "siege_tactics"),
    (Technology, "replaceable_parts"),
    (Technology, "steel"),
    (Technology, "electricity"),
    (Technology, "advanced_flight"),
    (Technology, "combined_arms"),
    (Technology, "lasers"),
    (Technology, "composites"),
    (Civic, "digital_democracy"),
];

pub(super) const WONDER_COMPLETION: &[(ResearchKind, &str)] = &[
    (Civic, "drama_and_poetry"),
    (Technology, "flight"),
    (Technology, "buttress"),
];

// The native district completion callback interleaves named and specialty rows.
pub(super) const DISTRICT_COMPLETION: &[(ResearchKind, &str)] = &[
    (Civic, "state_workforce"),
    (Civic, "military_training"),
    (Civic, "recorded_history"),
    (Civic, "civil_engineering"),
    (Civic, "professional_sports"),
    (Civic, "space_race"),
    (Technology, "mathematics"),
    (Technology, "military_engineering"),
    (Technology, "cartography"),
    (Technology, "sanitation"),
    (Technology, "synthetic_materials"),
];

pub(super) struct ImprovementTrigger {
    pub(super) research: (ResearchKind, &'static str),
    pub(super) source: ImprovementSource,
    condition: Option<Condition>,
}

pub(super) enum ImprovementSource {
    Creation,
    Counted {
        kind: ImprovementKind,
        resource: ResourceRequirement,
    },
    ExactResource {
        improvement: ImprovementKind,
        resource: ResourceKind,
    },
}

pub(super) enum ResourceRequirement {
    Unrestricted,
    Revealed,
}

use ResourceRequirement::{Revealed, Unrestricted};

const fn creation(research: (ResearchKind, &'static str)) -> ImprovementTrigger {
    ImprovementTrigger {
        research,
        source: ImprovementSource::Creation,
        condition: None,
    }
}

const fn counted(
    research: (ResearchKind, &'static str),
    kind: ImprovementKind,
    minimum: u32,
    resource: ResourceRequirement,
) -> ImprovementTrigger {
    ImprovementTrigger {
        research,
        source: ImprovementSource::Counted { kind, resource },
        condition: Some(Condition::AtLeast(
            Metric::UnpillagedImprovements(Some(kind)),
            minimum,
        )),
    }
}

const fn exact_resource(
    research: (ResearchKind, &'static str),
    improvement: ImprovementKind,
    resource: ResourceKind,
) -> ImprovementTrigger {
    ImprovementTrigger {
        research,
        source: ImprovementSource::ExactResource {
            improvement,
            resource,
        },
        condition: Some(Condition::ResourceImprovementEvent {
            improvement,
            resource,
        }),
    }
}

// Creation callbacks walk these rows in stock order. Counted rows also run on repair and purchase.
pub(super) const IMPROVEMENT_TRIGGERS: &[ImprovementTrigger] = &[
    creation((Civic, "craftsmanship")),
    counted((Civic, "feudalism"), ImprovementKind::Farm, 6, Unrestricted),
    counted(
        (Technology, "irrigation"),
        ImprovementKind::Farm,
        1,
        Revealed,
    ),
    counted(
        (Technology, "masonry"),
        ImprovementKind::Quarry,
        1,
        Revealed,
    ),
    counted((Technology, "wheel"), ImprovementKind::Mine, 1, Revealed),
    counted(
        (Technology, "celestial_navigation"),
        ImprovementKind::FishingBoats,
        2,
        Revealed,
    ),
    counted(
        (Technology, "horseback_riding"),
        ImprovementKind::Pasture,
        1,
        Revealed,
    ),
    exact_resource(
        (Technology, "iron_working"),
        ImprovementKind::Mine,
        ResourceKind::Iron,
    ),
    counted(
        (Technology, "apprenticeship"),
        ImprovementKind::Mine,
        3,
        Unrestricted,
    ),
    counted(
        (Technology, "mass_production"),
        ImprovementKind::LumberMill,
        1,
        Unrestricted,
    ),
    counted(
        (Technology, "ballistics"),
        ImprovementKind::Fort,
        2,
        Unrestricted,
    ),
    exact_resource(
        (Technology, "rifling"),
        ImprovementKind::Mine,
        ResourceKind::Niter,
    ),
    creation((Technology, "steel")),
    exact_resource(
        (Technology, "plastics"),
        ImprovementKind::OilWell,
        ResourceKind::Oil,
    ),
    exact_resource(
        (Technology, "nanotechnology"),
        ImprovementKind::Mine,
        ResourceKind::Aluminum,
    ),
    counted(
        (Civic, "environmentalism"),
        ImprovementKind::SolarFarm,
        2,
        Unrestricted,
    ),
    exact_resource(
        (Civic, "corporate_libertarianism"),
        ImprovementKind::Mine,
        ResourceKind::Uranium,
    ),
];

fn at_publication(kind: ResearchKind, key: &str) -> bool {
    match (kind, key) {
        (Technology, "sailing") | (Civic, "early_empire" | "civil_service" | "urbanization") => {
            false
        }
        row => {
            !WONDER_COMPLETION.contains(&row)
                && !UNIT_CREATION.contains(&row)
                && !DISTRICT_COMPLETION.contains(&row)
                && !IMPROVEMENT_TRIGGERS
                    .iter()
                    .any(|entry| entry.research == row)
        }
    }
}

fn ordered(mut entries: Vec<Entry>) -> Vec<Entry> {
    entries.sort_unstable_by_key(|(key, _)| *key);
    entries
}

fn at_least(key: &'static str, metric: Metric, count: u32) -> Entry {
    (key, Condition::AtLeast(metric, count))
}

static TECHNOLOGIES: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    use Condition::*;
    use Metric::*;
    ordered(vec![
        at_least("archery", Kills("slinger"), 1),
        at_least("astrology", Historical(H::NaturalWonderDiscovered), 1),
        at_least("bronze_working", Historical(H::BarbarianKills), 3),
        at_least("irrigation", Historical(H::ResourceFarmBuilt), 1),
        at_least("masonry", Historical(H::QuarryBuilt), 1),
        at_least("sailing", Historical(H::CoastalCityFounded), 1),
        at_least("wheel", Historical(H::ResourceMineBuilt), 1),
        at_least("writing", MetMajors, 1),
        at_least(
            "celestial_navigation",
            ImprovementResources(ImprovementKind::FishingBoats),
            2,
        ),
        at_least("construction", Buildings(BuildingKind::WaterMill), 1),
        at_least("currency", TradeRoutes, 1),
        at_least("engineering", Buildings(BuildingKind::AncientWalls), 1),
        at_least("horseback_riding", Historical(H::PastureBuilt), 1),
        at_least("iron_working", Historical(H::IronMineBuilt), 1),
        at_least("mathematics", SpecialtyKinds, 3),
        at_least("shipbuilding", Units("galley"), 2),
        at_least("apprenticeship", Improvements(ImprovementKind::Mine), 3),
        ("buttress", WonderEraAtLeast(Era::Classical)),
        at_least("castles", GovernmentSlots, 6),
        at_least("education", GreatPeopleClass(Class::Scientist), 1),
        at_least("machinery", Units("archer"), 3),
        at_least("military_engineering", Districts(DistrictKind::Aqueduct), 1),
        at_least("military_tactics", Kills("spearman"), 1),
        ("stirrups", Civic("feudalism")),
        ("astronomy", UniversityByMountain),
        ("banking", Civic("guilds")),
        at_least("cartography", Units("caravel"), 2),
        at_least("gunpowder", Buildings(BuildingKind::Armory), 1),
        at_least(
            "mass_production",
            Improvements(ImprovementKind::LumberMill),
            1,
        ),
        at_least("metal_casting", Units("crossbowman"), 2),
        at_least("printing", Buildings(BuildingKind::University), 2),
        at_least("siege_tactics", Units("trebuchet"), 2),
        at_least("square_rigging", Kills("musketman"), 1),
        at_least("ballistics", Historical(H::FortBuilt), 2),
        at_least("economics", Buildings(BuildingKind::Bank), 2),
        at_least("industrialization", Buildings(BuildingKind::Workshop), 2),
        at_least("military_science", Kills("knight"), 1),
        at_least("rifling", Historical(H::NiterMineBuilt), 1),
        at_least("sanitation", Districts(DistrictKind::Neighborhood), 2),
        ("scientific_theory", Civic("enlightenment")),
        at_least("steam_power", Buildings(BuildingKind::Shipyard), 2),
        at_least("chemistry", Historical(H::AllianceLevelTwo), 1),
        at_least("combustion", Historical(H::ArtifactExtracted), 1),
        at_least("electricity", Units("privateer"), 2),
        ("flight", WonderEraAtLeast(Era::Industrial)),
        at_least("radio", Parks, 1),
        at_least("refining", Buildings(BuildingKind::CoalPowerPlant), 1),
        at_least("replaceable_parts", Units("line_infantry"), 3),
        (
            "steel",
            All(vec![
                AtLeast(Historical(H::CoalMineBuilt), 1),
                AtLeast(Units("ironclad"), 1),
            ]),
        ),
        at_least(
            "advanced_ballistics",
            Buildings(BuildingKind::OilPowerPlant),
            1,
        ),
        at_least("advanced_flight", Units("biplane"), 2),
        at_least("combined_arms", Armies, 3),
        at_least("computers", GovernmentSlots, 8),
        ("nuclear_fission", ExternalOnly("great scientist or spy")),
        at_least("plastics", Historical(H::OilWellBuilt), 1),
        ("rocketry", ExternalOnly("great scientist or spy")),
        at_least("synthetic_materials", Districts(DistrictKind::Aerodrome), 2),
        at_least("composites", Units("tank"), 3),
        at_least("guidance_systems", Victims("fighter"), 1),
        at_least("lasers", Units("drone"), 2),
        at_least("nanotechnology", Historical(H::AluminumMineBuilt), 1),
        at_least(
            "nuclear_fusion",
            Buildings(BuildingKind::NuclearPowerPlant),
            1,
        ),
        ("robotics", Civic("globalization")),
        at_least("satellites", Buildings(BuildingKind::BroadcastCenter), 2),
        ("stealth_technology", ExternalOnly("great scientist or spy")),
        ("telecommunications", ExternalOnly("great scientist or spy")),
        ("advanced_ai", ExternalOnly("spy")),
        ("advanced_power_cells", ExternalOnly("spy")),
        ("cybernetics", ExternalOnly("spy")),
        ("offworld_mission", ExternalOnly("spy")),
        ("predictive_systems", ExternalOnly("spy")),
        ("seasteads", ExternalOnly("spy")),
        ("smart_materials", ExternalOnly("spy")),
        ("animal_husbandry", Unavailable("no ordinary Eureka")),
        ("mining", Unavailable("no ordinary Eureka")),
        ("pottery", Unavailable("no ordinary Eureka")),
        ("future_tech", Unavailable("no ordinary Eureka")),
    ])
});

static CIVICS: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    use Condition::*;
    use Metric::*;
    ordered(vec![
        at_least("craftsmanship", ImprovementsTotal, 3),
        at_least("early_empire", CityPopulation, 6),
        at_least("foreign_trade", Historical(H::ContinentDiscovered), 1),
        at_least("military_tradition", Historical(H::CampCleared), 1),
        ("mysticism", Pantheon),
        ("state_workforce", CompletedSpecialtyDistrict),
        at_least(
            "defensive_tactics",
            Historical(H::DeclarationOfWarReceived),
            1,
        ),
        at_least("drama_and_poetry", Historical(H::WonderBuilt), 1),
        ("games_and_recreation", Technology("construction")),
        at_least("military_training", Districts(DistrictKind::Encampment), 1),
        at_least("political_philosophy", MetCityStates, 3),
        at_least("recorded_history", Districts(DistrictKind::Campus), 2),
        ("theology", Religion),
        at_least("civil_service", MaximumPopulation, 10),
        at_least("divine_right", Buildings(BuildingKind::Temple), 2),
        at_least("feudalism", Improvements(ImprovementKind::Farm), 6),
        at_least("guilds", Buildings(BuildingKind::Market), 2),
        at_least("medieval_faires", TradeRoutes, 4),
        at_least("mercenaries", LandCombatUnits, 8),
        at_least("naval_tradition", Kills("quadrireme"), 1),
        ("diplomatic_service", Alliance),
        at_least("exploration", Units("caravel"), 2),
        at_least("humanism", GreatPeopleClass(Class::Artist), 1),
        at_least("mercantilism", GreatPeopleClass(Class::Merchant), 1),
        at_least("reformed_church", ReligionCities, 6),
        at_least("enlightenment", GreatPeople, 3),
        at_least("civil_engineering", SpecialtyKinds, 7),
        ("colonialism", Technology("astronomy")),
        at_least("nationalism", Historical(H::WarDeclaredWithCasusBelli), 1),
        at_least(
            "natural_history",
            Buildings(BuildingKind::ArchaeologicalMuseum),
            1,
        ),
        at_least("opera_and_ballet", Buildings(BuildingKind::ArtMuseum), 1),
        at_least("scorched_earth", Kills("field_cannon"), 1),
        at_least("urbanization", MaximumPopulation, 15),
        at_least("capitalism", Buildings(BuildingKind::StockExchange), 2),
        at_least("communism", Buildings(BuildingKind::Factory), 3),
        ("conservation", BreathtakingNeighborhood),
        ("mass_media", Technology("radio")),
        at_least("mobilization", Corps, 3),
        at_least("nuclear_program", Buildings(BuildingKind::ResearchLab), 1),
        at_least("democracy", Buildings(BuildingKind::Sewer), 4),
        at_least("fascism", Buildings(BuildingKind::MilitaryAcademy), 3),
        ("cold_war", Technology("nuclear_fission")),
        ("cultural_heritage", ThemedBuilding),
        at_least(
            "professional_sports",
            Districts(DistrictKind::EntertainmentComplex),
            2,
        ),
        ("rapid_deployment", ForeignContinentAirfield),
        at_least("space_race", Districts(DistrictKind::Spaceport), 1),
        at_least(
            "environmentalism",
            Improvements(ImprovementKind::SolarFarm),
            2,
        ),
        at_least("globalization", Buildings(BuildingKind::Airport), 2),
        ("social_media", Technology("telecommunications")),
        at_least("digital_democracy", Units("rock_band"), 1),
        ("synthetic_technocracy", Technology("robotics")),
        at_least(
            "corporate_libertarianism",
            ResourceImproved(ResourceKind::Uranium),
            1,
        ),
        at_least("near_future_governance", GovernmentSlots, 10),
        ("code_of_laws", Unavailable("no ordinary Inspiration")),
        ("ideology", Unavailable("no ordinary Inspiration")),
        ("cultural_hegemony", Unavailable("no ordinary Inspiration")),
        ("exodus_imperative", Unavailable("no ordinary Inspiration")),
        ("future_civic", Unavailable("no ordinary Inspiration")),
        (
            "global_warming_mitigation",
            Unavailable("no ordinary Inspiration"),
        ),
        (
            "information_warfare",
            Unavailable("no ordinary Inspiration"),
        ),
        (
            "smart_power_doctrine",
            Unavailable("no ordinary Inspiration"),
        ),
    ])
});

fn entries(kind: ResearchKind) -> &'static [Entry] {
    match kind {
        ResearchKind::Technology => &TECHNOLOGIES,
        ResearchKind::Civic => &CIVICS,
    }
}

fn installed_condition(
    kind: ResearchKind,
    key: &str,
    authored: &'static Condition,
) -> &'static Condition {
    if let Some(condition) = IMPROVEMENT_TRIGGERS
        .iter()
        .find(|entry| entry.research == (kind, key))
        .and_then(|entry| entry.condition.as_ref())
    {
        return condition;
    }
    static STEEL: LazyLock<Condition> = LazyLock::new(|| {
        Condition::All(vec![
            Condition::AtLeast(Metric::Units("ironclad"), 1),
            Condition::AtLeast(
                Metric::ImprovementOnResource(ImprovementKind::Mine, ResourceKind::Coal),
                1,
            ),
        ])
    });
    match (kind, key) {
        (Civic, "craftsmanship") => &Condition::AtLeast(Metric::UnpillagedImprovements(None), 3),
        (Civic, "drama_and_poetry") => &Condition::WorldWonder,
        (Civic, "scorched_earth") => &Condition::AtLeast(Metric::Units("field_cannon"), 2),
        (Civic, "military_training") => {
            &Condition::AtLeast(Metric::CompletedDistricts(DistrictKind::Encampment), 1)
        }
        (Civic, "recorded_history") => {
            &Condition::AtLeast(Metric::CompletedDistricts(DistrictKind::Campus), 2)
        }
        (Civic, "professional_sports") => &Condition::AtLeast(
            Metric::CompletedDistricts(DistrictKind::EntertainmentComplex),
            2,
        ),
        (Civic, "space_race") => {
            &Condition::AtLeast(Metric::CompletedDistricts(DistrictKind::Spaceport), 1)
        }
        (Technology, "military_engineering") => {
            &Condition::AtLeast(Metric::CompletedDistricts(DistrictKind::Aqueduct), 1)
        }
        (Technology, "cartography") => {
            &Condition::AtLeast(Metric::CompletedDistricts(DistrictKind::Harbor), 2)
        }
        (Technology, "sanitation") => {
            &Condition::AtLeast(Metric::CompletedDistricts(DistrictKind::Neighborhood), 2)
        }
        (Technology, "synthetic_materials") => {
            &Condition::AtLeast(Metric::CompletedDistricts(DistrictKind::Aerodrome), 2)
        }
        (Technology, "steel") => &STEEL,
        _ => authored,
    }
}

/// Ordinary and external-only conditions both have a stock Boost row.
pub(crate) fn stock_boost_percent(kind: ResearchKind, key: &str) -> Option<i32> {
    let catalog = entries(kind);
    let index = catalog.binary_search_by(|entry| entry.0.cmp(key)).ok()?;
    if matches!(catalog[index].1, Condition::Unavailable(_)) {
        return None;
    }
    Some(if kind.is_civic() && key == "near_future_governance" {
        90
    } else {
        40
    })
}

/// Return the declared Boost condition for this research item.
pub fn condition(key: &str, civic: bool) -> Condition {
    let kind = ResearchKind::from_civic(civic);
    let entries = entries(kind);
    match entries.binary_search_by(|entry| entry.0.cmp(key)) {
        Ok(index) => installed_condition(kind, key, &entries[index].1).clone(),
        Err(_) => Condition::Unavailable("no declared trigger for custom research"),
    }
}

#[derive(Clone, Copy)]
pub(super) struct Automatic {
    pub(super) key: &'static str,
    pub(super) kind: ResearchKind,
    pub(super) condition: &'static Condition,
}

pub(super) fn automatic_entry(
    rules: &Ruleset,
    kind: ResearchKind,
    key: &'static str,
) -> Option<Automatic> {
    if !kind.definitions(rules).contains_key(key) {
        return None;
    }
    let entries = entries(kind);
    let (_, condition) = &entries[entries.binary_search_by_key(&key, |entry| entry.0).ok()?];
    let condition = installed_condition(kind, key, condition);
    (!matches!(
        condition,
        Condition::ExternalOnly(_) | Condition::Unavailable(_)
    ))
    .then_some(Automatic {
        key,
        kind,
        condition,
    })
}

pub(super) fn publication_conditions() -> impl Iterator<Item = Automatic> {
    ResearchKind::ALL.into_iter().flat_map(move |kind| {
        entries(kind)
            .iter()
            .filter_map(move |&(key, ref condition)| {
                let condition = installed_condition(kind, key, condition);
                (at_publication(kind, key)
                    && !matches!(
                        condition,
                        Condition::ExternalOnly(_) | Condition::Unavailable(_)
                    ))
                .then_some(Automatic {
                    key,
                    kind,
                    condition,
                })
            })
    })
}

pub(super) fn publication(rules: &Ruleset) -> impl Iterator<Item = Automatic> + '_ {
    automatic(rules).filter(move |entry| at_publication(entry.kind, entry.key))
}

/// Visit only installed automatic triggers, in technology then civic key order.
pub(super) fn automatic(rules: &Ruleset) -> impl Iterator<Item = Automatic> + '_ {
    ResearchKind::ALL.into_iter().flat_map(move |kind| {
        let mut installed = kind.definitions(rules).keys().peekable();
        entries(kind)
            .iter()
            .filter_map(move |&(key, ref condition)| {
                let condition = installed_condition(kind, key, condition);
                if matches!(
                    condition,
                    Condition::ExternalOnly(_) | Condition::Unavailable(_)
                ) {
                    return None;
                }
                loop {
                    match installed.peek()?.as_str().cmp(key) {
                        Ordering::Less => {
                            installed.next();
                        }
                        Ordering::Equal => {
                            installed.next();
                            return Some(Automatic {
                                key,
                                kind,
                                condition,
                            });
                        }
                        Ordering::Greater => return None,
                    }
                }
            })
    })
}
