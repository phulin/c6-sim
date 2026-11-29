//! Stable identities and membership for the stock research trees.
use std::{fmt, iter::FusedIterator, marker::PhantomData};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::rules::stock_kinds::{StockKind, stock_kind};

/// A set of stock research IDs, indexed independently of the installed rules.
#[derive(Clone, PartialEq, Eq)]
pub struct ResearchMembership<I> {
    bits: u128,
    kind: PhantomData<I>,
}

pub type Completions<I> = ResearchMembership<I>;

impl<I: StockKind> ResearchMembership<I> {
    fn mask(id: I) -> u128 {
        const { assert!(I::ALL.len() <= u128::BITS as usize) };
        1 << id.index()
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn contains(&self, id: &I) -> bool {
        self.bits & Self::mask(*id) != 0
    }

    pub fn insert(&mut self, id: I) -> bool {
        let mask = Self::mask(id);
        let inserted = self.bits & mask == 0;
        self.bits |= mask;
        inserted
    }

    pub fn remove(&mut self, id: &I) -> bool {
        let mask = Self::mask(*id);
        let removed = self.bits & mask != 0;
        self.bits &= !mask;
        removed
    }

    pub fn clear(&mut self) {
        self.bits = 0;
    }

    pub fn is_empty(&self) -> bool {
        self.bits == 0
    }

    pub fn len(&self) -> usize {
        self.bits.count_ones() as usize
    }

    /// Returns members in lexical key order.
    pub fn iter(&self) -> ResearchMembershipIter<I> {
        ResearchMembershipIter(self.clone())
    }

    pub fn union(&self, other: &Self) -> ResearchMembershipIter<I> {
        ResearchMembershipIter(Self {
            bits: self.bits | other.bits,
            kind: PhantomData,
        })
    }

    pub fn difference(&self, other: &Self) -> ResearchMembershipIter<I> {
        ResearchMembershipIter(Self {
            bits: self.bits & !other.bits,
            kind: PhantomData,
        })
    }
}

impl<I> Default for ResearchMembership<I> {
    fn default() -> Self {
        Self {
            bits: 0,
            kind: PhantomData,
        }
    }
}

impl<I: StockKind> fmt::Debug for ResearchMembership<I> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_set().entries(self).finish()
    }
}

impl<I: StockKind> Extend<I> for ResearchMembership<I> {
    fn extend<T: IntoIterator<Item = I>>(&mut self, values: T) {
        for id in values {
            self.insert(id);
        }
    }
}

impl<'a, I: StockKind> Extend<&'a I> for ResearchMembership<I> {
    fn extend<T: IntoIterator<Item = &'a I>>(&mut self, values: T) {
        self.extend(values.into_iter().copied());
    }
}

impl<I: StockKind> FromIterator<I> for ResearchMembership<I> {
    fn from_iter<T: IntoIterator<Item = I>>(values: T) -> Self {
        let mut membership = Self::new();
        membership.extend(values);
        membership
    }
}

impl<I: StockKind, const N: usize> From<[I; N]> for ResearchMembership<I> {
    fn from(values: [I; N]) -> Self {
        values.into_iter().collect()
    }
}

#[derive(Clone)]
pub struct ResearchMembershipIter<I>(ResearchMembership<I>);

impl<I: StockKind> Iterator for ResearchMembershipIter<I> {
    type Item = &'static I;

    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let index = self.0.bits.trailing_zeros() as usize;
        self.0.bits &= self.0.bits - 1;
        Some(&I::ALL[index])
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.0.len();
        (len, Some(len))
    }
}

impl<I: StockKind> DoubleEndedIterator for ResearchMembershipIter<I> {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let index = u128::BITS - 1 - self.0.bits.leading_zeros();
        self.0.bits &= !(1 << index);
        Some(&I::ALL[index as usize])
    }
}

impl<I: StockKind> ExactSizeIterator for ResearchMembershipIter<I> {}
impl<I: StockKind> FusedIterator for ResearchMembershipIter<I> {}

impl<I: StockKind> IntoIterator for &ResearchMembership<I> {
    type Item = &'static I;
    type IntoIter = ResearchMembershipIter<I>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<I: StockKind> IntoIterator for ResearchMembership<I> {
    type Item = I;
    type IntoIter = std::iter::Copied<ResearchMembershipIter<I>>;

    fn into_iter(self) -> Self::IntoIter {
        ResearchMembershipIter(self).copied()
    }
}

impl<I: StockKind + Serialize> Serialize for ResearchMembership<I> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self)
    }
}

impl<'de, I: StockKind + Deserialize<'de>> Deserialize<'de> for ResearchMembership<I> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MembershipVisitor<I>(PhantomData<I>);

        impl<'de, I: StockKind + Deserialize<'de>> de::Visitor<'de> for MembershipVisitor<I> {
            type Value = ResearchMembership<I>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a sequence")
            }

            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut membership = ResearchMembership::new();
                while let Some(id) = seq.next_element()? {
                    membership.insert(id);
                }
                Ok(membership)
            }
        }

        deserializer.deserialize_seq(MembershipVisitor(PhantomData))
    }
}

stock_kind!(
    /// A stock technology in the Gathering Storm tree.
    TechnologyId, "technology" {
        AdvancedAi = "advanced_ai",
        AdvancedBallistics = "advanced_ballistics",
        AdvancedFlight = "advanced_flight",
        AdvancedPowerCells = "advanced_power_cells",
        AnimalHusbandry = "animal_husbandry",
        Apprenticeship = "apprenticeship",
        Archery = "archery",
        Astrology = "astrology",
        Astronomy = "astronomy",
        Ballistics = "ballistics",
        Banking = "banking",
        BronzeWorking = "bronze_working",
        Buttress = "buttress",
        Cartography = "cartography",
        Castles = "castles",
        CelestialNavigation = "celestial_navigation",
        Chemistry = "chemistry",
        CombinedArms = "combined_arms",
        Combustion = "combustion",
        Composites = "composites",
        Computers = "computers",
        Construction = "construction",
        Currency = "currency",
        Cybernetics = "cybernetics",
        Economics = "economics",
        Education = "education",
        Electricity = "electricity",
        Engineering = "engineering",
        Flight = "flight",
        FutureTech = "future_tech",
        GuidanceSystems = "guidance_systems",
        Gunpowder = "gunpowder",
        HorsebackRiding = "horseback_riding",
        Industrialization = "industrialization",
        IronWorking = "iron_working",
        Irrigation = "irrigation",
        Lasers = "lasers",
        Machinery = "machinery",
        Masonry = "masonry",
        MassProduction = "mass_production",
        Mathematics = "mathematics",
        MetalCasting = "metal_casting",
        MilitaryEngineering = "military_engineering",
        MilitaryScience = "military_science",
        MilitaryTactics = "military_tactics",
        Mining = "mining",
        Nanotechnology = "nanotechnology",
        NuclearFission = "nuclear_fission",
        NuclearFusion = "nuclear_fusion",
        OffworldMission = "offworld_mission",
        Plastics = "plastics",
        Pottery = "pottery",
        PredictiveSystems = "predictive_systems",
        Printing = "printing",
        Radio = "radio",
        Refining = "refining",
        ReplaceableParts = "replaceable_parts",
        Rifling = "rifling",
        Robotics = "robotics",
        Rocketry = "rocketry",
        Sailing = "sailing",
        Sanitation = "sanitation",
        Satellites = "satellites",
        ScientificTheory = "scientific_theory",
        Seasteads = "seasteads",
        Shipbuilding = "shipbuilding",
        SiegeTactics = "siege_tactics",
        SmartMaterials = "smart_materials",
        SquareRigging = "square_rigging",
        StealthTechnology = "stealth_technology",
        SteamPower = "steam_power",
        Steel = "steel",
        Stirrups = "stirrups",
        SyntheticMaterials = "synthetic_materials",
        Telecommunications = "telecommunications",
        Wheel = "wheel",
        Writing = "writing",
    }
);

stock_kind!(
    /// A stock civic in the Gathering Storm tree.
    CivicId, "civic" {
        Capitalism = "capitalism",
        CivilEngineering = "civil_engineering",
        CivilService = "civil_service",
        CodeOfLaws = "code_of_laws",
        ColdWar = "cold_war",
        Colonialism = "colonialism",
        Communism = "communism",
        Conservation = "conservation",
        CorporateLibertarianism = "corporate_libertarianism",
        Craftsmanship = "craftsmanship",
        CulturalHegemony = "cultural_hegemony",
        CulturalHeritage = "cultural_heritage",
        DefensiveTactics = "defensive_tactics",
        Democracy = "democracy",
        DigitalDemocracy = "digital_democracy",
        DiplomaticService = "diplomatic_service",
        DivineRight = "divine_right",
        DramaAndPoetry = "drama_and_poetry",
        EarlyEmpire = "early_empire",
        Enlightenment = "enlightenment",
        Environmentalism = "environmentalism",
        ExodusImperative = "exodus_imperative",
        Exploration = "exploration",
        Fascism = "fascism",
        Feudalism = "feudalism",
        ForeignTrade = "foreign_trade",
        FutureCivic = "future_civic",
        GamesAndRecreation = "games_and_recreation",
        GlobalWarmingMitigation = "global_warming_mitigation",
        Globalization = "globalization",
        Guilds = "guilds",
        Humanism = "humanism",
        Ideology = "ideology",
        InformationWarfare = "information_warfare",
        MassMedia = "mass_media",
        MedievalFaires = "medieval_faires",
        Mercantilism = "mercantilism",
        Mercenaries = "mercenaries",
        MilitaryTradition = "military_tradition",
        MilitaryTraining = "military_training",
        Mobilization = "mobilization",
        Mysticism = "mysticism",
        Nationalism = "nationalism",
        NaturalHistory = "natural_history",
        NavalTradition = "naval_tradition",
        NearFutureGovernance = "near_future_governance",
        NuclearProgram = "nuclear_program",
        OperaAndBallet = "opera_and_ballet",
        PoliticalPhilosophy = "political_philosophy",
        ProfessionalSports = "professional_sports",
        RapidDeployment = "rapid_deployment",
        RecordedHistory = "recorded_history",
        ReformedChurch = "reformed_church",
        ScorchedEarth = "scorched_earth",
        SmartPowerDoctrine = "smart_power_doctrine",
        SocialMedia = "social_media",
        SpaceRace = "space_race",
        StateWorkforce = "state_workforce",
        SyntheticTechnocracy = "synthetic_technocracy",
        Theology = "theology",
        Urbanization = "urbanization",
    }
);

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn typed_membership_matches_ordered_set_across_both_words() {
        let mut technologies = ResearchMembership::new();
        let mut reference = BTreeSet::new();
        for &id in TechnologyId::ALL.iter().rev() {
            assert_eq!(technologies.insert(id), reference.insert(id));
            assert_eq!(technologies.insert(id), reference.insert(id));
        }
        for id in TechnologyId::ALL.iter().step_by(3) {
            assert_eq!(technologies.remove(id), reference.remove(id));
            assert_eq!(technologies.remove(id), reference.remove(id));
        }
        for id in TechnologyId::ALL {
            assert_eq!(technologies.contains(id), reference.contains(id));
        }
        assert_eq!(technologies.len(), reference.len());
        let mut iter = technologies.iter();
        let mut expected = reference.iter();
        while expected.len() != 0 {
            assert_eq!(iter.len(), expected.len());
            assert_eq!(iter.next(), expected.next());
            assert_eq!(iter.next_back(), expected.next_back());
        }
        assert_eq!(iter.next(), None);
        assert_eq!(iter.next_back(), None);
        let other = [TechnologyId::AdvancedAi, TechnologyId::Writing].into();
        let other_reference = BTreeSet::from([TechnologyId::AdvancedAi, TechnologyId::Writing]);
        assert!(
            technologies
                .union(&other)
                .eq(reference.union(&other_reference))
        );
        assert!(
            technologies
                .difference(&other)
                .eq(reference.difference(&other_reference))
        );
        assert!(technologies.clone().into_iter().eq(reference));
        technologies.clear();
        assert!(technologies.is_empty());
    }

    #[test]
    fn research_membership_loads_and_writes_legacy_key_arrays() {
        let input = r#"["writing","sailing","seasteads","seasteads","pottery"]"#;
        let loaded: ResearchMembership<TechnologyId> = serde_json::from_str(input).unwrap();
        let legacy: BTreeSet<TechnologyId> = serde_json::from_str(input).unwrap();
        assert_eq!(
            serde_json::to_vec(&loaded).unwrap(),
            serde_json::to_vec(&legacy).unwrap(),
        );
        assert_eq!(loaded, legacy.into_iter().collect());

        let input = r#"["urbanization","code_of_laws","code_of_laws"]"#;
        let loaded: ResearchMembership<CivicId> = serde_json::from_str(input).unwrap();
        assert_eq!(loaded, [CivicId::CodeOfLaws, CivicId::Urbanization].into());
        assert_eq!(
            serde_json::to_string(&loaded).unwrap(),
            r#"["code_of_laws","urbanization"]"#,
        );
        assert!(serde_json::from_str::<ResearchMembership<CivicId>>(r#"["writing"]"#).is_err());
    }
}
