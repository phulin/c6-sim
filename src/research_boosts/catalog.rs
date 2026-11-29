//! Conditions are data, never parsed from localized description strings.
use super::Historical as H;
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::model::ResourceKind;
use crate::model::UnitKind;
use crate::{
    culture::Class,
    model::Era,
    research::{
        ResearchKey, ResearchKind,
        membership::{CivicId, TechnologyId},
    },
    rules::{Ruleset, UnitClass},
};
use std::{cmp::Ordering, sync::LazyLock};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Metric {
    Historical(H),
    Kills(UnitKind),
    Victims(UnitKind),
    Units(UnitKind),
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
    Technology(TechnologyId),
    Civic(CivicId),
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
    pub key: ResearchKey,
    pub civic: bool,
    pub condition: Condition,
}

type Entry = (ResearchKey, Condition);

use ResearchKind::{Civic, Technology};

// The native unit creation callbacks walk the installed Boosts rows in this order.
pub(super) const UNIT_CREATION: &[(ResearchKind, ResearchKey)] = &[
    (Civic, ResearchKey::Civic(CivicId::Mercenaries)),
    (Civic, ResearchKey::Civic(CivicId::Exploration)),
    (Civic, ResearchKey::Civic(CivicId::Humanism)),
    (Civic, ResearchKey::Civic(CivicId::Mercantilism)),
    (Civic, ResearchKey::Civic(CivicId::ScorchedEarth)),
    (Civic, ResearchKey::Civic(CivicId::Mobilization)),
    (
        Technology,
        ResearchKey::Technology(TechnologyId::Shipbuilding),
    ),
    (Technology, ResearchKey::Technology(TechnologyId::Machinery)),
    (Technology, ResearchKey::Technology(TechnologyId::Education)),
    (
        Technology,
        ResearchKey::Technology(TechnologyId::MetalCasting),
    ),
    (
        Technology,
        ResearchKey::Technology(TechnologyId::SiegeTactics),
    ),
    (
        Technology,
        ResearchKey::Technology(TechnologyId::ReplaceableParts),
    ),
    (Technology, ResearchKey::Technology(TechnologyId::Steel)),
    (
        Technology,
        ResearchKey::Technology(TechnologyId::Electricity),
    ),
    (
        Technology,
        ResearchKey::Technology(TechnologyId::AdvancedFlight),
    ),
    (
        Technology,
        ResearchKey::Technology(TechnologyId::CombinedArms),
    ),
    (Technology, ResearchKey::Technology(TechnologyId::Lasers)),
    (
        Technology,
        ResearchKey::Technology(TechnologyId::Composites),
    ),
    (Civic, ResearchKey::Civic(CivicId::DigitalDemocracy)),
];

pub(super) const WONDER_COMPLETION: &[(ResearchKind, ResearchKey)] = &[
    (Civic, ResearchKey::Civic(CivicId::DramaAndPoetry)),
    (Technology, ResearchKey::Technology(TechnologyId::Flight)),
    (Technology, ResearchKey::Technology(TechnologyId::Buttress)),
];

// The native district completion callback interleaves named and specialty rows.
pub(super) const DISTRICT_COMPLETION: &[(ResearchKind, ResearchKey)] = &[
    (Civic, ResearchKey::Civic(CivicId::StateWorkforce)),
    (Civic, ResearchKey::Civic(CivicId::MilitaryTraining)),
    (Civic, ResearchKey::Civic(CivicId::RecordedHistory)),
    (Civic, ResearchKey::Civic(CivicId::CivilEngineering)),
    (Civic, ResearchKey::Civic(CivicId::ProfessionalSports)),
    (Civic, ResearchKey::Civic(CivicId::SpaceRace)),
    (
        Technology,
        ResearchKey::Technology(TechnologyId::Mathematics),
    ),
    (
        Technology,
        ResearchKey::Technology(TechnologyId::MilitaryEngineering),
    ),
    (
        Technology,
        ResearchKey::Technology(TechnologyId::Cartography),
    ),
    (
        Technology,
        ResearchKey::Technology(TechnologyId::Sanitation),
    ),
    (
        Technology,
        ResearchKey::Technology(TechnologyId::SyntheticMaterials),
    ),
];

pub(super) struct ImprovementTrigger {
    pub(super) research: (ResearchKind, ResearchKey),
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

const fn creation(research: (ResearchKind, ResearchKey)) -> ImprovementTrigger {
    ImprovementTrigger {
        research,
        source: ImprovementSource::Creation,
        condition: None,
    }
}

const fn counted(
    research: (ResearchKind, ResearchKey),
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
    research: (ResearchKind, ResearchKey),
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
    creation((Civic, ResearchKey::Civic(CivicId::Craftsmanship))),
    counted(
        (Civic, ResearchKey::Civic(CivicId::Feudalism)),
        ImprovementKind::Farm,
        6,
        Unrestricted,
    ),
    counted(
        (
            Technology,
            ResearchKey::Technology(TechnologyId::Irrigation),
        ),
        ImprovementKind::Farm,
        1,
        Revealed,
    ),
    counted(
        (Technology, ResearchKey::Technology(TechnologyId::Masonry)),
        ImprovementKind::Quarry,
        1,
        Revealed,
    ),
    counted(
        (Technology, ResearchKey::Technology(TechnologyId::Wheel)),
        ImprovementKind::Mine,
        1,
        Revealed,
    ),
    counted(
        (
            Technology,
            ResearchKey::Technology(TechnologyId::CelestialNavigation),
        ),
        ImprovementKind::FishingBoats,
        2,
        Revealed,
    ),
    counted(
        (
            Technology,
            ResearchKey::Technology(TechnologyId::HorsebackRiding),
        ),
        ImprovementKind::Pasture,
        1,
        Revealed,
    ),
    exact_resource(
        (
            Technology,
            ResearchKey::Technology(TechnologyId::IronWorking),
        ),
        ImprovementKind::Mine,
        ResourceKind::Iron,
    ),
    counted(
        (
            Technology,
            ResearchKey::Technology(TechnologyId::Apprenticeship),
        ),
        ImprovementKind::Mine,
        3,
        Unrestricted,
    ),
    counted(
        (
            Technology,
            ResearchKey::Technology(TechnologyId::MassProduction),
        ),
        ImprovementKind::LumberMill,
        1,
        Unrestricted,
    ),
    counted(
        (
            Technology,
            ResearchKey::Technology(TechnologyId::Ballistics),
        ),
        ImprovementKind::Fort,
        2,
        Unrestricted,
    ),
    exact_resource(
        (Technology, ResearchKey::Technology(TechnologyId::Rifling)),
        ImprovementKind::Mine,
        ResourceKind::Niter,
    ),
    creation((Technology, ResearchKey::Technology(TechnologyId::Steel))),
    exact_resource(
        (Technology, ResearchKey::Technology(TechnologyId::Plastics)),
        ImprovementKind::OilWell,
        ResourceKind::Oil,
    ),
    exact_resource(
        (
            Technology,
            ResearchKey::Technology(TechnologyId::Nanotechnology),
        ),
        ImprovementKind::Mine,
        ResourceKind::Aluminum,
    ),
    counted(
        (Civic, ResearchKey::Civic(CivicId::Environmentalism)),
        ImprovementKind::SolarFarm,
        2,
        Unrestricted,
    ),
    exact_resource(
        (Civic, ResearchKey::Civic(CivicId::CorporateLibertarianism)),
        ImprovementKind::Mine,
        ResourceKind::Uranium,
    ),
];

// Event-only rows stay on their existing synchronous callbacks. Meeting their
// snapshot condition alone cannot publish a boost.
fn at_publication(kind: ResearchKind, key: ResearchKey) -> bool {
    match (kind, key) {
        (Technology, ResearchKey::Technology(TechnologyId::Sailing))
        | (
            Civic,
            ResearchKey::Civic(CivicId::EarlyEmpire)
            | ResearchKey::Civic(CivicId::CivilService)
            | ResearchKey::Civic(CivicId::Urbanization),
        ) => false,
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

fn at_least(key: ResearchKey, metric: Metric, count: u32) -> Entry {
    (key, Condition::AtLeast(metric, count))
}

static TECHNOLOGIES: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    use Condition::*;
    use Metric::*;
    ordered(vec![
        at_least(
            ResearchKey::Technology(TechnologyId::Archery),
            Kills(UnitKind::Slinger),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Astrology),
            Historical(H::NaturalWonderDiscovered),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::BronzeWorking),
            Historical(H::BarbarianKills),
            3,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Irrigation),
            Historical(H::ResourceFarmBuilt),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Masonry),
            Historical(H::QuarryBuilt),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Sailing),
            Historical(H::CoastalCityFounded),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Wheel),
            Historical(H::ResourceMineBuilt),
            1,
        ),
        at_least(ResearchKey::Technology(TechnologyId::Writing), MetMajors, 1),
        at_least(
            ResearchKey::Technology(TechnologyId::CelestialNavigation),
            ImprovementResources(ImprovementKind::FishingBoats),
            2,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Construction),
            Buildings(BuildingKind::WaterMill),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Currency),
            TradeRoutes,
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Engineering),
            Buildings(BuildingKind::AncientWalls),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::HorsebackRiding),
            Historical(H::PastureBuilt),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::IronWorking),
            Historical(H::IronMineBuilt),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Mathematics),
            SpecialtyKinds,
            3,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Shipbuilding),
            Units(UnitKind::Galley),
            2,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Apprenticeship),
            Improvements(ImprovementKind::Mine),
            3,
        ),
        (
            ResearchKey::Technology(TechnologyId::Buttress),
            WonderEraAtLeast(Era::Classical),
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Castles),
            GovernmentSlots,
            6,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Education),
            GreatPeopleClass(Class::Scientist),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Machinery),
            Units(UnitKind::Archer),
            3,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::MilitaryEngineering),
            Districts(DistrictKind::Aqueduct),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::MilitaryTactics),
            Kills(UnitKind::Spearman),
            1,
        ),
        (
            ResearchKey::Technology(TechnologyId::Stirrups),
            Civic(CivicId::Feudalism),
        ),
        (
            ResearchKey::Technology(TechnologyId::Astronomy),
            UniversityByMountain,
        ),
        (
            ResearchKey::Technology(TechnologyId::Banking),
            Civic(CivicId::Guilds),
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Cartography),
            Units(UnitKind::Caravel),
            2,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Gunpowder),
            Buildings(BuildingKind::Armory),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::MassProduction),
            Improvements(ImprovementKind::LumberMill),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::MetalCasting),
            Units(UnitKind::Crossbowman),
            2,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Printing),
            Buildings(BuildingKind::University),
            2,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::SiegeTactics),
            Units(UnitKind::Trebuchet),
            2,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::SquareRigging),
            Kills(UnitKind::Musketman),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Ballistics),
            Historical(H::FortBuilt),
            2,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Economics),
            Buildings(BuildingKind::Bank),
            2,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Industrialization),
            Buildings(BuildingKind::Workshop),
            2,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::MilitaryScience),
            Kills(UnitKind::Knight),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Rifling),
            Historical(H::NiterMineBuilt),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Sanitation),
            Districts(DistrictKind::Neighborhood),
            2,
        ),
        (
            ResearchKey::Technology(TechnologyId::ScientificTheory),
            Civic(CivicId::Enlightenment),
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::SteamPower),
            Buildings(BuildingKind::Shipyard),
            2,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Chemistry),
            Historical(H::AllianceLevelTwo),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Combustion),
            Historical(H::ArtifactExtracted),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Electricity),
            Units(UnitKind::Privateer),
            2,
        ),
        (
            ResearchKey::Technology(TechnologyId::Flight),
            WonderEraAtLeast(Era::Industrial),
        ),
        at_least(ResearchKey::Technology(TechnologyId::Radio), Parks, 1),
        at_least(
            ResearchKey::Technology(TechnologyId::Refining),
            Buildings(BuildingKind::CoalPowerPlant),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::ReplaceableParts),
            Units(UnitKind::LineInfantry),
            3,
        ),
        (
            ResearchKey::Technology(TechnologyId::Steel),
            All(vec![
                AtLeast(Historical(H::CoalMineBuilt), 1),
                AtLeast(Units(UnitKind::Ironclad), 1),
            ]),
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::AdvancedBallistics),
            Buildings(BuildingKind::OilPowerPlant),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::AdvancedFlight),
            Units(UnitKind::Biplane),
            2,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::CombinedArms),
            Armies,
            3,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Computers),
            GovernmentSlots,
            8,
        ),
        (
            ResearchKey::Technology(TechnologyId::NuclearFission),
            ExternalOnly("great scientist or spy"),
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Plastics),
            Historical(H::OilWellBuilt),
            1,
        ),
        (
            ResearchKey::Technology(TechnologyId::Rocketry),
            ExternalOnly("great scientist or spy"),
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::SyntheticMaterials),
            Districts(DistrictKind::Aerodrome),
            2,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Composites),
            Units(UnitKind::Tank),
            3,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::GuidanceSystems),
            Victims(UnitKind::Fighter),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Lasers),
            Units(UnitKind::Drone),
            2,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Nanotechnology),
            Historical(H::AluminumMineBuilt),
            1,
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::NuclearFusion),
            Buildings(BuildingKind::NuclearPowerPlant),
            1,
        ),
        (
            ResearchKey::Technology(TechnologyId::Robotics),
            Civic(CivicId::Globalization),
        ),
        at_least(
            ResearchKey::Technology(TechnologyId::Satellites),
            Buildings(BuildingKind::BroadcastCenter),
            2,
        ),
        (
            ResearchKey::Technology(TechnologyId::StealthTechnology),
            ExternalOnly("great scientist or spy"),
        ),
        (
            ResearchKey::Technology(TechnologyId::Telecommunications),
            ExternalOnly("great scientist or spy"),
        ),
        (
            ResearchKey::Technology(TechnologyId::AdvancedAi),
            ExternalOnly("spy"),
        ),
        (
            ResearchKey::Technology(TechnologyId::AdvancedPowerCells),
            ExternalOnly("spy"),
        ),
        (
            ResearchKey::Technology(TechnologyId::Cybernetics),
            ExternalOnly("spy"),
        ),
        (
            ResearchKey::Technology(TechnologyId::OffworldMission),
            ExternalOnly("spy"),
        ),
        (
            ResearchKey::Technology(TechnologyId::PredictiveSystems),
            ExternalOnly("spy"),
        ),
        (
            ResearchKey::Technology(TechnologyId::Seasteads),
            ExternalOnly("spy"),
        ),
        (
            ResearchKey::Technology(TechnologyId::SmartMaterials),
            ExternalOnly("spy"),
        ),
        (
            ResearchKey::Technology(TechnologyId::AnimalHusbandry),
            Unavailable("no ordinary Eureka"),
        ),
        (
            ResearchKey::Technology(TechnologyId::Mining),
            Unavailable("no ordinary Eureka"),
        ),
        (
            ResearchKey::Technology(TechnologyId::Pottery),
            Unavailable("no ordinary Eureka"),
        ),
        (
            ResearchKey::Technology(TechnologyId::FutureTech),
            Unavailable("no ordinary Eureka"),
        ),
    ])
});

static CIVICS: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    use Condition::*;
    use Metric::*;
    ordered(vec![
        at_least(
            ResearchKey::Civic(CivicId::Craftsmanship),
            ImprovementsTotal,
            3,
        ),
        at_least(ResearchKey::Civic(CivicId::EarlyEmpire), CityPopulation, 6),
        at_least(
            ResearchKey::Civic(CivicId::ForeignTrade),
            Historical(H::ContinentDiscovered),
            1,
        ),
        at_least(
            ResearchKey::Civic(CivicId::MilitaryTradition),
            Historical(H::CampCleared),
            1,
        ),
        (ResearchKey::Civic(CivicId::Mysticism), Pantheon),
        (
            ResearchKey::Civic(CivicId::StateWorkforce),
            CompletedSpecialtyDistrict,
        ),
        at_least(
            ResearchKey::Civic(CivicId::DefensiveTactics),
            Historical(H::DeclarationOfWarReceived),
            1,
        ),
        at_least(
            ResearchKey::Civic(CivicId::DramaAndPoetry),
            Historical(H::WonderBuilt),
            1,
        ),
        (
            ResearchKey::Civic(CivicId::GamesAndRecreation),
            Technology(TechnologyId::Construction),
        ),
        at_least(
            ResearchKey::Civic(CivicId::MilitaryTraining),
            Districts(DistrictKind::Encampment),
            1,
        ),
        at_least(
            ResearchKey::Civic(CivicId::PoliticalPhilosophy),
            MetCityStates,
            3,
        ),
        at_least(
            ResearchKey::Civic(CivicId::RecordedHistory),
            Districts(DistrictKind::Campus),
            2,
        ),
        (ResearchKey::Civic(CivicId::Theology), Religion),
        at_least(
            ResearchKey::Civic(CivicId::CivilService),
            MaximumPopulation,
            10,
        ),
        at_least(
            ResearchKey::Civic(CivicId::DivineRight),
            Buildings(BuildingKind::Temple),
            2,
        ),
        at_least(
            ResearchKey::Civic(CivicId::Feudalism),
            Improvements(ImprovementKind::Farm),
            6,
        ),
        at_least(
            ResearchKey::Civic(CivicId::Guilds),
            Buildings(BuildingKind::Market),
            2,
        ),
        at_least(ResearchKey::Civic(CivicId::MedievalFaires), TradeRoutes, 4),
        at_least(ResearchKey::Civic(CivicId::Mercenaries), LandCombatUnits, 8),
        at_least(
            ResearchKey::Civic(CivicId::NavalTradition),
            Kills(UnitKind::Quadrireme),
            1,
        ),
        (ResearchKey::Civic(CivicId::DiplomaticService), Alliance),
        at_least(
            ResearchKey::Civic(CivicId::Exploration),
            Units(UnitKind::Caravel),
            2,
        ),
        at_least(
            ResearchKey::Civic(CivicId::Humanism),
            GreatPeopleClass(Class::Artist),
            1,
        ),
        at_least(
            ResearchKey::Civic(CivicId::Mercantilism),
            GreatPeopleClass(Class::Merchant),
            1,
        ),
        at_least(
            ResearchKey::Civic(CivicId::ReformedChurch),
            ReligionCities,
            6,
        ),
        at_least(ResearchKey::Civic(CivicId::Enlightenment), GreatPeople, 3),
        at_least(
            ResearchKey::Civic(CivicId::CivilEngineering),
            SpecialtyKinds,
            7,
        ),
        (
            ResearchKey::Civic(CivicId::Colonialism),
            Technology(TechnologyId::Astronomy),
        ),
        at_least(
            ResearchKey::Civic(CivicId::Nationalism),
            Historical(H::WarDeclaredWithCasusBelli),
            1,
        ),
        at_least(
            ResearchKey::Civic(CivicId::NaturalHistory),
            Buildings(BuildingKind::ArchaeologicalMuseum),
            1,
        ),
        at_least(
            ResearchKey::Civic(CivicId::OperaAndBallet),
            Buildings(BuildingKind::ArtMuseum),
            1,
        ),
        at_least(
            ResearchKey::Civic(CivicId::ScorchedEarth),
            Kills(UnitKind::FieldCannon),
            1,
        ),
        at_least(
            ResearchKey::Civic(CivicId::Urbanization),
            MaximumPopulation,
            15,
        ),
        at_least(
            ResearchKey::Civic(CivicId::Capitalism),
            Buildings(BuildingKind::StockExchange),
            2,
        ),
        at_least(
            ResearchKey::Civic(CivicId::Communism),
            Buildings(BuildingKind::Factory),
            3,
        ),
        (
            ResearchKey::Civic(CivicId::Conservation),
            BreathtakingNeighborhood,
        ),
        (
            ResearchKey::Civic(CivicId::MassMedia),
            Technology(TechnologyId::Radio),
        ),
        at_least(ResearchKey::Civic(CivicId::Mobilization), Corps, 3),
        at_least(
            ResearchKey::Civic(CivicId::NuclearProgram),
            Buildings(BuildingKind::ResearchLab),
            1,
        ),
        at_least(
            ResearchKey::Civic(CivicId::Democracy),
            Buildings(BuildingKind::Sewer),
            4,
        ),
        at_least(
            ResearchKey::Civic(CivicId::Fascism),
            Buildings(BuildingKind::MilitaryAcademy),
            3,
        ),
        (
            ResearchKey::Civic(CivicId::ColdWar),
            Technology(TechnologyId::NuclearFission),
        ),
        (
            ResearchKey::Civic(CivicId::CulturalHeritage),
            ThemedBuilding,
        ),
        at_least(
            ResearchKey::Civic(CivicId::ProfessionalSports),
            Districts(DistrictKind::EntertainmentComplex),
            2,
        ),
        (
            ResearchKey::Civic(CivicId::RapidDeployment),
            ForeignContinentAirfield,
        ),
        at_least(
            ResearchKey::Civic(CivicId::SpaceRace),
            Districts(DistrictKind::Spaceport),
            1,
        ),
        at_least(
            ResearchKey::Civic(CivicId::Environmentalism),
            Improvements(ImprovementKind::SolarFarm),
            2,
        ),
        at_least(
            ResearchKey::Civic(CivicId::Globalization),
            Buildings(BuildingKind::Airport),
            2,
        ),
        (
            ResearchKey::Civic(CivicId::SocialMedia),
            Technology(TechnologyId::Telecommunications),
        ),
        at_least(
            ResearchKey::Civic(CivicId::DigitalDemocracy),
            Units(UnitKind::RockBand),
            1,
        ),
        (
            ResearchKey::Civic(CivicId::SyntheticTechnocracy),
            Technology(TechnologyId::Robotics),
        ),
        at_least(
            ResearchKey::Civic(CivicId::CorporateLibertarianism),
            ResourceImproved(ResourceKind::Uranium),
            1,
        ),
        at_least(
            ResearchKey::Civic(CivicId::NearFutureGovernance),
            GovernmentSlots,
            10,
        ),
        (
            ResearchKey::Civic(CivicId::CodeOfLaws),
            Unavailable("no ordinary Inspiration"),
        ),
        (
            ResearchKey::Civic(CivicId::Ideology),
            Unavailable("no ordinary Inspiration"),
        ),
        (
            ResearchKey::Civic(CivicId::CulturalHegemony),
            Unavailable("no ordinary Inspiration"),
        ),
        (
            ResearchKey::Civic(CivicId::ExodusImperative),
            Unavailable("no ordinary Inspiration"),
        ),
        (
            ResearchKey::Civic(CivicId::FutureCivic),
            Unavailable("no ordinary Inspiration"),
        ),
        (
            ResearchKey::Civic(CivicId::GlobalWarmingMitigation),
            Unavailable("no ordinary Inspiration"),
        ),
        (
            ResearchKey::Civic(CivicId::InformationWarfare),
            Unavailable("no ordinary Inspiration"),
        ),
        (
            ResearchKey::Civic(CivicId::SmartPowerDoctrine),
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
    key: ResearchKey,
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
            Condition::AtLeast(Metric::Units(UnitKind::Ironclad), 1),
            Condition::AtLeast(
                Metric::ImprovementOnResource(ImprovementKind::Mine, ResourceKind::Coal),
                1,
            ),
        ])
    });
    match (kind, key) {
        (Civic, ResearchKey::Civic(CivicId::Craftsmanship)) => {
            &Condition::AtLeast(Metric::UnpillagedImprovements(None), 3)
        }
        (Civic, ResearchKey::Civic(CivicId::DramaAndPoetry)) => &Condition::WorldWonder,
        (Civic, ResearchKey::Civic(CivicId::ScorchedEarth)) => {
            &Condition::AtLeast(Metric::Units(UnitKind::FieldCannon), 2)
        }
        (Civic, ResearchKey::Civic(CivicId::MilitaryTraining)) => {
            &Condition::AtLeast(Metric::CompletedDistricts(DistrictKind::Encampment), 1)
        }
        (Civic, ResearchKey::Civic(CivicId::RecordedHistory)) => {
            &Condition::AtLeast(Metric::CompletedDistricts(DistrictKind::Campus), 2)
        }
        (Civic, ResearchKey::Civic(CivicId::ProfessionalSports)) => &Condition::AtLeast(
            Metric::CompletedDistricts(DistrictKind::EntertainmentComplex),
            2,
        ),
        (Civic, ResearchKey::Civic(CivicId::SpaceRace)) => {
            &Condition::AtLeast(Metric::CompletedDistricts(DistrictKind::Spaceport), 1)
        }
        (Technology, ResearchKey::Technology(TechnologyId::MilitaryEngineering)) => {
            &Condition::AtLeast(Metric::CompletedDistricts(DistrictKind::Aqueduct), 1)
        }
        (Technology, ResearchKey::Technology(TechnologyId::Cartography)) => {
            &Condition::AtLeast(Metric::CompletedDistricts(DistrictKind::Harbor), 2)
        }
        (Technology, ResearchKey::Technology(TechnologyId::Sanitation)) => {
            &Condition::AtLeast(Metric::CompletedDistricts(DistrictKind::Neighborhood), 2)
        }
        (Technology, ResearchKey::Technology(TechnologyId::SyntheticMaterials)) => {
            &Condition::AtLeast(Metric::CompletedDistricts(DistrictKind::Aerodrome), 2)
        }
        (Technology, ResearchKey::Technology(TechnologyId::Steel)) => &STEEL,
        _ => authored,
    }
}

/// Ordinary and external-only conditions both have a stock Boost row.
pub(crate) fn stock_boost_percent(kind: ResearchKind, key: &ResearchKey) -> Option<i32> {
    let catalog = entries(kind);
    let index = catalog.binary_search_by(|entry| entry.0.cmp(key)).ok()?;
    if matches!(catalog[index].1, Condition::Unavailable(_)) {
        return None;
    }
    Some(
        if *key == ResearchKey::Civic(CivicId::NearFutureGovernance) {
            90
        } else {
            40
        },
    )
}

/// Return the declared Boost condition for this research item.
pub fn condition(key: &ResearchKey, civic: bool) -> Condition {
    let kind = ResearchKind::from_civic(civic);
    let entries = entries(kind);
    match entries.binary_search_by(|entry| entry.0.cmp(key)) {
        Ok(index) => installed_condition(kind, *key, &entries[index].1).clone(),
        Err(_) => Condition::Unavailable("no declared trigger for this research item"),
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Automatic {
    pub(super) key: ResearchKey,
    pub(super) kind: ResearchKind,
    pub(super) condition: &'static Condition,
}

/// Standing inputs for which every authoritative write notifies publication.
/// Other standing conditions still use a snapshot check on conservative passes.
#[derive(Clone, Copy)]
pub(super) enum RecordedInput {
    HasResearch(ResearchKey),
    KilledUnitWith(UnitKind),
    KilledUnit(UnitKind),
    KilledBarbarian,
    Occurred(H),
}

impl Automatic {
    pub(super) fn recorded_input(self) -> Option<RecordedInput> {
        use RecordedInput::*;
        match *self.condition {
            Condition::Technology(id) => Some(HasResearch(id.into())),
            Condition::Civic(id) => Some(HasResearch(id.into())),
            Condition::AtLeast(Metric::Kills(kind), _) => Some(KilledUnitWith(kind)),
            Condition::AtLeast(Metric::Victims(kind), _) => Some(KilledUnit(kind)),
            Condition::AtLeast(Metric::Historical(H::BarbarianKills), _) => Some(KilledBarbarian),
            Condition::AtLeast(Metric::Historical(event), _) => Some(Occurred(event)),
            _ => None,
        }
    }
}

pub(super) fn automatic_entry(
    rules: &Ruleset,
    kind: ResearchKind,
    key: ResearchKey,
) -> Option<Automatic> {
    if !kind.definitions(rules).contains_key(&key) {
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

pub(super) fn publication(rules: &Ruleset) -> impl Iterator<Item = Automatic> + '_ {
    automatic(rules).filter(|entry| {
        &entry.key != entry.kind.repeatable_key() && at_publication(entry.kind, entry.key)
    })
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
                    match (*installed.peek()?).cmp(&key) {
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
