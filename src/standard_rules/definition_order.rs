//! Definition order in ordinary Gathering Storm. Supplemental definitions follow in key order.
use crate::model::BuildingKind;
use crate::model::{DistrictKind, UnitKind, WonderKind};

use crate::research::{
    ResearchKey,
    ResearchKey::{Civic as civic, Technology as tech},
    membership::{CivicId, TechnologyId},
};

use crate::rules::{DistrictDef, UnitCatalog, UnitDef, stock_kinds::KindMap};

/// District entries in stock order, then any remaining districts in key order.
pub(crate) fn district_entries(
    catalog: &KindMap<DistrictKind, DistrictDef>,
) -> impl Iterator<Item = (DistrictKind, &DistrictDef)> + '_ {
    DISTRICTS
        .iter()
        .filter_map(move |&kind| catalog.get(kind).map(|definition| (kind, definition)))
        .chain(catalog.iter().filter(|(kind, _)| !DISTRICTS.contains(kind)))
}

pub(crate) fn building_entries(
    catalog: &KindMap<BuildingKind, crate::rules::BuildingDef>,
) -> impl Iterator<Item = (BuildingKind, &crate::rules::BuildingDef)> + '_ {
    BUILDINGS
        .iter()
        .filter_map(move |&kind| catalog.get(kind).map(|definition| (kind, definition)))
        .chain(catalog.iter().filter(|(kind, _)| !BUILDINGS.contains(kind)))
}

pub(crate) fn unit_entries(catalog: &UnitCatalog) -> impl Iterator<Item = (UnitKind, &UnitDef)> {
    UNITS
        .iter()
        .filter_map(move |&kind| catalog.get(kind).map(|definition| (kind, definition)))
        .chain(catalog.iter().filter(|(kind, _)| !UNITS.contains(kind)))
}

#[rustfmt::skip]
pub(crate) const UNITS: &[UnitKind] = &[
    UnitKind::Settler, UnitKind::Builder, UnitKind::Trader, UnitKind::Missionary, UnitKind::Apostle,
    UnitKind::Inquisitor, UnitKind::Guru, UnitKind::WarriorMonk, UnitKind::Archaeologist, UnitKind::GreatGeneral,
    UnitKind::GreatAdmiral, UnitKind::GreatEngineer, UnitKind::GreatMerchant, UnitKind::GreatProphet, UnitKind::GreatScientist,
    UnitKind::GreatWriter, UnitKind::GreatArtist, UnitKind::GreatMusician, UnitKind::Spy, UnitKind::Naturalist,
    UnitKind::Scout, UnitKind::Warrior, UnitKind::Slinger, UnitKind::BarbarianHorseman, UnitKind::BarbarianHorseArcher,
    UnitKind::WarCart, UnitKind::Galley, UnitKind::VikingLongship, UnitKind::Archer, UnitKind::Spearman,
    UnitKind::HeavyChariot, UnitKind::BatteringRam, UnitKind::Hoplite, UnitKind::Swordsman, UnitKind::Horseman,
    UnitKind::SakaHorseArcher, UnitKind::Legion, UnitKind::NgaoMbeba, UnitKind::Catapult, UnitKind::SiegeTower,
    UnitKind::Quadrireme, UnitKind::MaryannuChariotArcher, UnitKind::Samurai, UnitKind::Berserker, UnitKind::Knight,
    UnitKind::Varu, UnitKind::Mamluk, UnitKind::Crossbowman, UnitKind::CrouchingTiger, UnitKind::MilitaryEngineer,
    UnitKind::Pikeman, UnitKind::Musketman, UnitKind::Conquistador, UnitKind::Caravel, UnitKind::Bombard,
    UnitKind::Frigate, UnitKind::Privateer, UnitKind::SeaDog, UnitKind::FieldCannon, UnitKind::Cavalry,
    UnitKind::Cossack, UnitKind::Redcoat, UnitKind::GardeImperiale, UnitKind::Medic, UnitKind::Ironclad,
    UnitKind::RoughRider, UnitKind::Ranger, UnitKind::ObservationBalloon, UnitKind::Biplane, UnitKind::Infantry,
    UnitKind::Artillery, UnitKind::Battleship, UnitKind::MinasGeraes, UnitKind::Submarine, UnitKind::UBoat,
    UnitKind::AntiTankCrew, UnitKind::Tank, UnitKind::Fighter, UnitKind::P51Mustang, UnitKind::Bomber,
    UnitKind::AntiAirGun, UnitKind::MachineGun, UnitKind::AircraftCarrier, UnitKind::Destroyer, UnitKind::Helicopter,
    UnitKind::NuclearSubmarine, UnitKind::MechanizedInfantry, UnitKind::RocketArtillery, UnitKind::MobileSam, UnitKind::JetFighter,
    UnitKind::JetBomber, UnitKind::MissileCruiser, UnitKind::ModernAt, UnitKind::ModernArmor, UnitKind::ManAtArms,
    UnitKind::LineInfantry, UnitKind::Trebuchet, UnitKind::SpecOps, UnitKind::Drone, UnitKind::PikeAndShot,
    UnitKind::SupplyConvoy, UnitKind::Skirmisher, UnitKind::Courser, UnitKind::Cuirassier, UnitKind::GiantDeathRobot,
    UnitKind::RockBand, UnitKind::Mountie, UnitKind::BlackArmy, UnitKind::Huszar, UnitKind::Warakaq,
    UnitKind::MandekaluCavalry, UnitKind::Toa, UnitKind::BarbaryCorsair, UnitKind::Bireme, UnitKind::Janissary,
    UnitKind::Carolean,
];

#[rustfmt::skip]
pub(crate) const DISTRICTS: &[DistrictKind] = &[
    DistrictKind::CityCenter, DistrictKind::HolySite, DistrictKind::Campus, DistrictKind::Encampment, DistrictKind::Harbor, DistrictKind::Aerodrome, DistrictKind::CommercialHub,
    DistrictKind::EntertainmentComplex, DistrictKind::TheaterSquare, DistrictKind::IndustrialZone, DistrictKind::Neighborhood, DistrictKind::Aqueduct, DistrictKind::Spaceport,
    DistrictKind::Acropolis, DistrictKind::Bath, DistrictKind::Hansa, DistrictKind::Lavra, DistrictKind::Mbanza, DistrictKind::StreetCarnival, DistrictKind::RoyalNavyDockyard,
    DistrictKind::GovernmentPlaza, DistrictKind::WaterPark, DistrictKind::Copacabana, DistrictKind::Canal, DistrictKind::Dam, DistrictKind::Cothon, DistrictKind::Suguba,
];

/// Relative order of ordinary Buildings in the Gathering Storm catalog.
#[rustfmt::skip]
pub(crate) const BUILDINGS: &[BuildingKind] = &[
    BuildingKind::Monument, BuildingKind::Palace, BuildingKind::Barracks, BuildingKind::Granary, BuildingKind::Library, BuildingKind::Shrine, BuildingKind::AncientWalls, BuildingKind::WaterMill,
    BuildingKind::Arena, BuildingKind::Lighthouse, BuildingKind::Market, BuildingKind::Stable, BuildingKind::Temple, BuildingKind::StaveChurch, BuildingKind::Amphitheater, BuildingKind::MedievalWalls,
    BuildingKind::University, BuildingKind::Madrasa, BuildingKind::Workshop, BuildingKind::Armory, BuildingKind::Shipyard, BuildingKind::Bank, BuildingKind::RenaissanceWalls, BuildingKind::ArtMuseum,
    BuildingKind::ArchaeologicalMuseum, BuildingKind::Factory, BuildingKind::ElectronicsFactory, BuildingKind::StockExchange, BuildingKind::MilitaryAcademy,
    BuildingKind::Sewer, BuildingKind::Zoo, BuildingKind::Hangar, BuildingKind::Seaport, BuildingKind::NuclearPowerPlant, BuildingKind::BroadcastCenter, BuildingKind::FilmStudio,
    BuildingKind::ResearchLab, BuildingKind::Airport, BuildingKind::Stadium, BuildingKind::Cathedral, BuildingKind::Gurdwara, BuildingKind::MeetingHouse, BuildingKind::Mosque, BuildingKind::Pagoda,
    BuildingKind::Synagogue, BuildingKind::Wat, BuildingKind::Stupa, BuildingKind::DarEMehr, BuildingKind::FerrisWheel, BuildingKind::Aquarium, BuildingKind::AquaticCenter,
    BuildingKind::AudienceChamber, BuildingKind::AncestralHall, BuildingKind::WarlordsThrone, BuildingKind::ForeignMinistry, BuildingKind::IntelligenceAgency,
    BuildingKind::GrandMastersChapel, BuildingKind::WarDepartment, BuildingKind::NationalHistoryMuseum, BuildingKind::RoyalSociety, BuildingKind::FoodMarket,
    BuildingKind::ShoppingMall, BuildingKind::FloodBarrier, BuildingKind::HydroelectricDam, BuildingKind::CoalPowerPlant, BuildingKind::OilPowerPlant,
    BuildingKind::GrandBazaar, BuildingKind::Marae, BuildingKind::QueensBibliotheque, BuildingKind::ThermalBath,
];

/// Relative order of World Wonders in the verified ordinary Building rows.
pub(crate) const WONDERS: &[WonderKind] = &[
    WonderKind::Stonehenge,
    WonderKind::HangingGardens,
    WonderKind::Pyramids,
    WonderKind::Oracle,
    WonderKind::GreatLighthouse,
    WonderKind::Colossus,
    WonderKind::Petra,
    WonderKind::Colosseum,
    WonderKind::GreatLibrary,
    WonderKind::MahabodhiTemple,
    WonderKind::TerracottaArmy,
    WonderKind::HagiaSophia,
    WonderKind::Alhambra,
    WonderKind::ChichenItza,
    WonderKind::MontStMichel,
    WonderKind::VenetianArsenal,
    WonderKind::GreatZimbabwe,
    WonderKind::ForbiddenCity,
    WonderKind::PotalaPalace,
    WonderKind::RuhrValley,
    WonderKind::BolshoiTheatre,
    WonderKind::OxfordUniversity,
    WonderKind::BigBen,
    WonderKind::Hermitage,
    WonderKind::EiffelTower,
    WonderKind::Broadway,
    WonderKind::CristoRedentor,
    WonderKind::EstadioDoMaracana,
    WonderKind::SydneyOperaHouse,
    WonderKind::GreatBath,
    WonderKind::MachuPicchu,
    WonderKind::MeenakshiTemple,
    WonderKind::UniversityOfSankore,
    WonderKind::Orszaghaz,
    WonderKind::PanamaCanal,
    WonderKind::GoldenGateBridge,
];

#[rustfmt::skip]
pub(crate) const TECHNOLOGIES: &[ResearchKey] = &[
    tech(TechnologyId::Pottery), tech(TechnologyId::AnimalHusbandry), tech(TechnologyId::Mining), tech(TechnologyId::Sailing), tech(TechnologyId::Astrology), tech(TechnologyId::Irrigation), tech(TechnologyId::Archery), tech(TechnologyId::Writing),
    tech(TechnologyId::Masonry), tech(TechnologyId::BronzeWorking), tech(TechnologyId::Wheel), tech(TechnologyId::CelestialNavigation), tech(TechnologyId::Currency), tech(TechnologyId::HorsebackRiding), tech(TechnologyId::IronWorking),
    tech(TechnologyId::Shipbuilding), tech(TechnologyId::Mathematics), tech(TechnologyId::Construction), tech(TechnologyId::Engineering), tech(TechnologyId::MilitaryTactics), tech(TechnologyId::Apprenticeship),
    tech(TechnologyId::Machinery), tech(TechnologyId::Education), tech(TechnologyId::Stirrups), tech(TechnologyId::MilitaryEngineering), tech(TechnologyId::Castles), tech(TechnologyId::Cartography), tech(TechnologyId::MassProduction),
    tech(TechnologyId::Banking), tech(TechnologyId::Gunpowder), tech(TechnologyId::Printing), tech(TechnologyId::SquareRigging), tech(TechnologyId::Astronomy), tech(TechnologyId::MetalCasting), tech(TechnologyId::SiegeTactics),
    tech(TechnologyId::Industrialization), tech(TechnologyId::ScientificTheory), tech(TechnologyId::Ballistics), tech(TechnologyId::MilitaryScience), tech(TechnologyId::SteamPower), tech(TechnologyId::Sanitation),
    tech(TechnologyId::Economics), tech(TechnologyId::Rifling), tech(TechnologyId::Flight), tech(TechnologyId::ReplaceableParts), tech(TechnologyId::Steel), tech(TechnologyId::Electricity), tech(TechnologyId::Radio), tech(TechnologyId::Chemistry),
    tech(TechnologyId::Combustion), tech(TechnologyId::AdvancedFlight), tech(TechnologyId::Rocketry), tech(TechnologyId::AdvancedBallistics), tech(TechnologyId::CombinedArms), tech(TechnologyId::Plastics), tech(TechnologyId::Computers),
    tech(TechnologyId::NuclearFission), tech(TechnologyId::SyntheticMaterials), tech(TechnologyId::Telecommunications), tech(TechnologyId::Satellites), tech(TechnologyId::GuidanceSystems), tech(TechnologyId::Lasers),
    tech(TechnologyId::Composites), tech(TechnologyId::StealthTechnology), tech(TechnologyId::Robotics), tech(TechnologyId::Nanotechnology), tech(TechnologyId::NuclearFusion), tech(TechnologyId::Buttress), tech(TechnologyId::Refining),
    tech(TechnologyId::Seasteads), tech(TechnologyId::AdvancedAi), tech(TechnologyId::AdvancedPowerCells), tech(TechnologyId::Cybernetics), tech(TechnologyId::SmartMaterials), tech(TechnologyId::PredictiveSystems),
    tech(TechnologyId::OffworldMission), tech(TechnologyId::FutureTech),
];

#[rustfmt::skip]
pub(crate) const CIVICS: &[ResearchKey] = &[
    civic(CivicId::CodeOfLaws), civic(CivicId::Craftsmanship), civic(CivicId::ForeignTrade), civic(CivicId::MilitaryTradition), civic(CivicId::StateWorkforce), civic(CivicId::EarlyEmpire),
    civic(CivicId::Mysticism), civic(CivicId::GamesAndRecreation), civic(CivicId::PoliticalPhilosophy), civic(CivicId::DramaAndPoetry), civic(CivicId::MilitaryTraining),
    civic(CivicId::DefensiveTactics), civic(CivicId::RecordedHistory), civic(CivicId::Theology), civic(CivicId::NavalTradition), civic(CivicId::Feudalism), civic(CivicId::CivilService),
    civic(CivicId::Mercenaries), civic(CivicId::MedievalFaires), civic(CivicId::Guilds), civic(CivicId::DivineRight), civic(CivicId::Exploration), civic(CivicId::Humanism), civic(CivicId::DiplomaticService),
    civic(CivicId::ReformedChurch), civic(CivicId::Mercantilism), civic(CivicId::Enlightenment), civic(CivicId::Colonialism), civic(CivicId::CivilEngineering), civic(CivicId::Nationalism),
    civic(CivicId::OperaAndBallet), civic(CivicId::NaturalHistory), civic(CivicId::ScorchedEarth), civic(CivicId::Urbanization), civic(CivicId::Conservation), civic(CivicId::Capitalism),
    civic(CivicId::NuclearProgram), civic(CivicId::MassMedia), civic(CivicId::Mobilization), civic(CivicId::Ideology), civic(CivicId::Democracy), civic(CivicId::Fascism), civic(CivicId::Communism), civic(CivicId::ColdWar),
    civic(CivicId::ProfessionalSports), civic(CivicId::CulturalHeritage), civic(CivicId::RapidDeployment), civic(CivicId::SpaceRace), civic(CivicId::Globalization), civic(CivicId::SocialMedia),
    civic(CivicId::FutureCivic), civic(CivicId::Environmentalism), civic(CivicId::CorporateLibertarianism), civic(CivicId::DigitalDemocracy), civic(CivicId::SyntheticTechnocracy),
    civic(CivicId::NearFutureGovernance), civic(CivicId::GlobalWarmingMitigation), civic(CivicId::SmartPowerDoctrine), civic(CivicId::InformationWarfare),
    civic(CivicId::ExodusImperative), civic(CivicId::CulturalHegemony),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_quest_entries_keep_stock_rows_before_lexical_supplements() {
        let units = [
            UnitKind::Warrior,
            UnitKind::WingedHussar,
            UnitKind::Archer,
            UnitKind::DeZevenProvincien,
            UnitKind::Scout,
        ]
        .into_iter()
        .map(|key| (key, UnitDef::default()))
        .collect();
        let ordered = unit_entries(&units)
            .map(|(kind, _)| kind)
            .collect::<Vec<_>>();
        assert_eq!(
            ordered,
            [
                UnitKind::Scout,
                UnitKind::Warrior,
                UnitKind::Archer,
                UnitKind::DeZevenProvincien,
                UnitKind::WingedHussar
            ]
        );
    }
}
