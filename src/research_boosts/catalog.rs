//! Conditions are data, never parsed from localized description strings.
use super::Historical as H;
use crate::{model::Era, rules::UnitClass};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Metric {
    Historical(H),
    Kills(&'static str),
    Victims(&'static str),
    Units(&'static str),
    Buildings(&'static str),
    Districts(&'static str),
    Improvements(&'static str),
    ImprovementResources(&'static str),
    ResourceImproved(&'static str),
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
    GreatPeopleClass(crate::culture::Class),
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
    WonderEraAtLeast(Era),
    UniversityByMountain,
    BreathtakingNeighborhood,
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

pub fn condition(key: &str, civic: bool) -> Condition {
    use Condition::*;
    use Metric::*;
    let n = |metric, count| AtLeast(metric, count);
    if !civic {
        match key {
            "archery" => n(Kills("slinger"), 1),
            "astrology" => Unavailable("natural-wonder identities and discovery are not modeled"),
            "bronze_working" => n(Historical(H::BarbarianKills), 3),
            "irrigation" => n(Historical(H::ResourceFarmBuilt), 1),
            "masonry" => n(Historical(H::QuarryBuilt), 1),
            "sailing" => n(Historical(H::CoastalCityFounded), 1),
            "wheel" => n(Historical(H::ResourceMineBuilt), 1),
            "writing" => n(MetMajors, 1),
            "celestial_navigation" => n(ImprovementResources("fishing_boats"), 2),
            "construction" => n(Buildings("water_mill"), 1),
            "currency" => n(TradeRoutes, 1),
            "engineering" => n(Buildings("ancient_walls"), 1),
            "horseback_riding" => n(Historical(H::PastureBuilt), 1),
            "iron_working" => n(Historical(H::IronMineBuilt), 1),
            "mathematics" => n(SpecialtyKinds, 3),
            "shipbuilding" => n(Units("galley"), 2),
            "apprenticeship" => n(Improvements("mine"), 3),
            "buttress" => WonderEraAtLeast(Era::Classical),
            "castles" => n(GovernmentSlots, 6),
            "education" => n(GreatPeopleClass(crate::culture::Class::Scientist), 1),
            "machinery" => n(Units("archer"), 3),
            "military_engineering" => n(Districts("aqueduct"), 1),
            "military_tactics" => n(Kills("spearman"), 1),
            "stirrups" => Civic("feudalism"),
            "astronomy" => UniversityByMountain,
            "banking" => Civic("guilds"),
            "cartography" => n(Units("caravel"), 2),
            "gunpowder" => n(Buildings("armory"), 1),
            "mass_production" => n(Improvements("lumber_mill"), 1),
            "metal_casting" => n(Units("crossbowman"), 2),
            "printing" => n(Buildings("university"), 2),
            "siege_tactics" => n(Units("trebuchet"), 2),
            "square_rigging" => n(Kills("musketman"), 1),
            "ballistics" => n(Historical(H::FortBuilt), 2),
            "economics" => n(Buildings("bank"), 2),
            "industrialization" => n(Buildings("workshop"), 3),
            "military_science" => n(Kills("knight"), 1),
            "rifling" => n(Historical(H::NiterMineBuilt), 1),
            "sanitation" => n(Districts("neighborhood"), 2),
            "scientific_theory" => Civic("enlightenment"),
            "steam_power" => n(Buildings("shipyard"), 2),
            "chemistry" => Unavailable("level-two research alliance progression is not modeled"),
            "combustion" => n(Historical(H::ArtifactExtracted), 1),
            "electricity" => n(Units("privateer"), 2),
            "flight" => WonderEraAtLeast(Era::Industrial),
            "radio" => n(Parks, 1),
            "refining" => n(Buildings("coal_power_plant"), 1),
            "replaceable_parts" => n(Units("line_infantry"), 3),
            "steel" => All(vec![
                n(Historical(H::CoalMineBuilt), 1),
                n(Units("ironclad"), 1),
            ]),
            "advanced_ballistics" => n(Buildings("oil_power_plant"), 1),
            "advanced_flight" => n(Units("biplane"), 2),
            "combined_arms" => n(Armies, 3),
            "computers" => n(GovernmentSlots, 8),
            "nuclear_fission" => ExternalOnly("great scientist or spy"),
            "plastics" => n(Historical(H::OilWellBuilt), 1),
            "rocketry" => ExternalOnly("great scientist or spy"),
            "synthetic_materials" => n(Districts("aerodrome"), 2),
            "composites" => n(Units("tank"), 3),
            "guidance_systems" => n(Victims("fighter"), 1),
            "lasers" => n(Units("drone"), 2),
            "nanotechnology" => n(Historical(H::AluminumMineBuilt), 1),
            "nuclear_fusion" => n(Buildings("nuclear_power_plant"), 1),
            "robotics" => Civic("globalization"),
            "satellites" => n(Buildings("broadcast_center"), 2),
            "stealth_technology" | "telecommunications" => ExternalOnly("great scientist or spy"),
            "advanced_ai"
            | "advanced_power_cells"
            | "cybernetics"
            | "offworld_mission"
            | "predictive_systems"
            | "seasteads"
            | "smart_materials" => {
                ExternalOnly("spy; randomized future technology layout unsupported")
            }
            "animal_husbandry" | "mining" | "pottery" | "future_tech" => {
                Unavailable("no ordinary Eureka")
            }
            _ => Unavailable("no declared trigger for custom research"),
        }
    } else {
        match key {
            "craftsmanship" => n(ImprovementsTotal, 3),
            "early_empire" => n(CityPopulation, 6),
            "foreign_trade" => Unavailable("continent identities and discovery are not modeled"),
            "military_tradition" => n(Historical(H::CampCleared), 1),
            "mysticism" => Pantheon,
            "state_workforce" => n(DistrictsTotal, 1),
            "defensive_tactics" => n(Historical(H::DeclarationOfWarReceived), 1),
            "drama_and_poetry" => n(Historical(H::WonderBuilt), 1),
            "games_and_recreation" => Technology("construction"),
            "military_training" => n(Districts("encampment"), 1),
            "political_philosophy" => n(MetCityStates, 3),
            "recorded_history" => n(Districts("campus"), 2),
            "theology" => Religion,
            "civil_service" => n(MaximumPopulation, 10),
            "divine_right" => n(Buildings("temple"), 2),
            "feudalism" => n(Improvements("farm"), 6),
            "guilds" => n(Buildings("market"), 2),
            "medieval_faires" => n(TradeRoutes, 4),
            "mercenaries" => n(LandCombatUnits, 8),
            "naval_tradition" => n(Kills("quadrireme"), 1),
            "diplomatic_service" => Alliance,
            "exploration" => n(Units("caravel"), 2),
            "humanism" => n(GreatPeopleClass(crate::culture::Class::Artist), 1),
            "mercantilism" => n(GreatPeopleClass(crate::culture::Class::Merchant), 1),
            "reformed_church" => n(ReligionCities, 6),
            "enlightenment" => n(GreatPeople, 3),
            "civil_engineering" => n(SpecialtyKinds, 7),
            "colonialism" => Technology("astronomy"),
            "nationalism" => Unavailable("casus-belli declarations are not modeled"),
            "natural_history" => n(Buildings("archaeological_museum"), 1),
            "opera_and_ballet" => n(Buildings("art_museum"), 1),
            "scorched_earth" => n(Kills("field_cannon"), 1),
            "urbanization" => n(MaximumPopulation, 15),
            "capitalism" => n(Buildings("stock_exchange"), 2),
            "communism" => n(Buildings("factory"), 3),
            "conservation" => BreathtakingNeighborhood,
            "mass_media" => Technology("radio"),
            "mobilization" => n(Corps, 3),
            "nuclear_program" => n(Buildings("research_lab"), 1),
            "democracy" => n(Buildings("sewer"), 4),
            "fascism" => n(Buildings("military_academy"), 3),
            "cold_war" => Technology("nuclear_fission"),
            "cultural_heritage" => ThemedBuilding,
            "professional_sports" => n(Districts("entertainment_complex"), 2),
            "rapid_deployment" => {
                Unavailable("foreign-continent aerodrome or airstrip requires continent identities")
            }
            "space_race" => n(Districts("spaceport"), 1),
            "environmentalism" => n(Improvements("solar_farm"), 2),
            "globalization" => n(Buildings("airport"), 2),
            "social_media" => Technology("telecommunications"),
            "digital_democracy" => {
                Unavailable("owning a Rock Band requires the unsupported Rock Band system")
            }
            "synthetic_technocracy" => Technology("robotics"),
            "corporate_libertarianism" => n(ResourceImproved("uranium"), 1),
            "near_future_governance" => n(GovernmentSlots, 10),
            "code_of_laws"
            | "ideology"
            | "cultural_hegemony"
            | "exodus_imperative"
            | "future_civic"
            | "global_warming_mitigation"
            | "information_warfare"
            | "smart_power_doctrine" => {
                Unavailable("no ordinary Inspiration; randomized future layout unsupported")
            }
            _ => Unavailable("no declared trigger for custom research"),
        }
    }
}
