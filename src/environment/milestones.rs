use super::ages::FormationKind;
use crate::culture::PersonDefId;
use crate::geography::{ContinentId, NaturalWonder};
use crate::ids::{CityId, DistrictId, PlayerId, PlotId};
use crate::model::{
    BuildingKind, DistrictKind, Era, ImprovementKind, ProjectKind, ResourceKind, UnitKind,
    WonderKind,
};
use crate::research::ResearchKey;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{collections::BTreeSet, fmt, str::FromStr};

/// Content named by the unique-infrastructure Historic Moment.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum InfrastructureKind {
    Building(BuildingKind),
    District(DistrictKind),
    Improvement(ImprovementKind),
}

impl InfrastructureKind {
    fn from_wire(key: &str) -> Option<Self> {
        if let Some(kind) = BuildingKind::from_key(key) {
            Some(Self::Building(kind))
        } else if let Some(kind) = DistrictKind::from_key(key) {
            Some(Self::District(kind))
        } else {
            ImprovementKind::from_key(key).map(Self::Improvement)
        }
    }
}

impl fmt::Display for InfrastructureKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Building(kind) => kind.fmt(formatter),
            Self::District(kind) => kind.fmt(formatter),
            Self::Improvement(kind) => kind.fmt(formatter),
        }
    }
}

impl Serialize for InfrastructureKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for InfrastructureKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let key = String::deserialize(deserializer)?;
        Self::from_wire(&key)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown infrastructure {key}")))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum BuildingMilestone {
    Science,
    GreatWork,
    Industrial,
    Aerodrome,
}

impl BuildingMilestone {
    const ALL: [Self; 4] = [
        Self::Science,
        Self::GreatWork,
        Self::Industrial,
        Self::Aerodrome,
    ];

    const fn prefix(self) -> &'static str {
        match self {
            Self::Science => "science-building",
            Self::GreatWork => "greatwork-building",
            Self::Industrial => "industrial-building",
            Self::Aerodrome => "aerodrome-building",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FirstUnitClass {
    Sea,
    Air,
    Strategic(ResourceKind),
    /// A legacy class whose spelling is preserved in snapshots.
    #[non_exhaustive]
    Other(String),
}

impl FirstUnitClass {
    fn from_key(key: &str) -> Option<Self> {
        match key {
            "sea" => Some(Self::Sea),
            "air" => Some(Self::Air),
            key => key
                .strip_prefix("strategic:")
                .and_then(ResourceKind::from_key)
                .map(Self::Strategic),
        }
    }
}

impl From<String> for FirstUnitClass {
    fn from(value: String) -> Self {
        Self::from_key(&value).unwrap_or_else(|| Self::Other(value))
    }
}

impl From<&str> for FirstUnitClass {
    fn from(value: &str) -> Self {
        Self::from_key(value).unwrap_or_else(|| Self::Other(value.to_owned()))
    }
}

impl fmt::Display for FirstUnitClass {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sea => formatter.write_str("sea"),
            Self::Air => formatter.write_str("air"),
            Self::Strategic(resource) => write!(formatter, "strategic:{resource}"),
            Self::Other(key) => formatter.write_str(key),
        }
    }
}

impl Serialize for FirstUnitClass {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for FirstUnitClass {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::from)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum MilestoneKey {
    ResearchBoost(ResearchKey),
    TechnologyEra(Era),
    CivicEra(Era),
    Building(BuildingMilestone, DistrictId, BuildingKind),
    Wonder(WonderKind),
    NaturalWonder(NaturalWonder),
    Continent(ContinentId),
    DistrictAdjacency(DistrictKind),
    DistrictFullyDeveloped(DistrictKind),
    Project(ProjectKind),
    GreatPerson(PersonDefId),
    Unique(InfrastructureKind),
    UniqueUnit(UnitKind),
    TribalVillage(PlotId),
    BarbarianCamp(PlotId),
    MetCivilization(PlayerId),
    CityStateFirstSuzerain(PlayerId),
    EnemyCityStatePacified(PlayerId),
    LeviedArmyStandsDown(PlayerId),
    CityStateArmyLevied(PlayerId),
    CityStateArmyLeviedNearEnemy(PlayerId),
    MetAllCivilizations,
    Circumnavigated,
    ReligionFounded,
    ReligionCompleted,
    PantheonFounded,
    GovernmentTier(u8),
    CityPopulation(u32),
    FirstNeighborhood,
    FirstUnit(FirstUnitClass),
    FirstFormation(FormationKind),
    CityFounded(CityId),
    CityOnNewContinent(CityId),
    CityConquered(CityId),
    CivilizationEliminated(PlayerId),
    CityReturnedToOriginalOwner(PlotId),
    HolyCityConverted(CityId),
    WartimeCityConverted(CityId),
    EmergencyWon(u32),
    AllianceLevel(PlayerId, u8),
    TradingPost(PlayerId),
    TradeCompleted(u64),
    SpyOperation(u64),
    FirstShipwreck,
    Artifact(u64),
    UnitKilled(u64),
    NationalPark(PlotId),
    FirstRockBandConcert,
    FirstSeasideResort,
    FirstCanal,
    FirstMountainTunnel,
    FirstRailroad,
    FirstPower,
    FirstGreenImprovement,
    FirstImprovementAfterDisaster,
    FloodPrevented(CityId),
    VolcanoSettlement(CityId),
    WorldCongressResolution(u32),
    DedicationDistrict(DistrictId),
    FirstReligiousConversion(CityId),
}

// Only canonical numbers identify an object. Old ledgers treated spellings
// such as "01" and "+1" as unrelated keys, so retain them verbatim.
fn parse_number<T: FromStr>(value: &str) -> Option<T> {
    if (value.len() > 1 && value.starts_with('0'))
        || !value.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    value.parse().ok()
}

impl MilestoneKey {
    fn from_wire(key: &str) -> Option<Self> {
        let Some((prefix, value)) = key.split_once(':') else {
            return Some(match key {
                "met-all" => Self::MetAllCivilizations,
                "circumnavigation" => Self::Circumnavigated,
                "religion-founded" => Self::ReligionFounded,
                "religion-completed" => Self::ReligionCompleted,
                "pantheon" => Self::PantheonFounded,
                "first-neighborhood" => Self::FirstNeighborhood,
                "first-corps" => Self::FirstFormation(FormationKind::Corps),
                "first-fleet" => Self::FirstFormation(FormationKind::Fleet),
                "first-army" => Self::FirstFormation(FormationKind::Army),
                "first-armada" => Self::FirstFormation(FormationKind::Armada),
                "first-shipwreck" => Self::FirstShipwreck,
                "first-rock-band-concert" => Self::FirstRockBandConcert,
                "first-seaside-resort" => Self::FirstSeasideResort,
                "first-canal" => Self::FirstCanal,
                "first-mountain-tunnel" => Self::FirstMountainTunnel,
                "first-railroad" => Self::FirstRailroad,
                "first-power" => Self::FirstPower,
                "first-green-improvement" => Self::FirstGreenImprovement,
                "first-improvement-after-disaster" => Self::FirstImprovementAfterDisaster,
                _ => return None,
            });
        };
        match prefix {
            "eureka" => value
                .parse()
                .ok()
                .map(|id| Self::ResearchBoost(ResearchKey::Technology(id))),
            "inspiration" => value
                .parse()
                .ok()
                .map(|id| Self::ResearchBoost(ResearchKey::Civic(id))),
            "technology-era" | "civic-era" => {
                use serde::de::value::{Error, StrDeserializer};
                let era = Era::deserialize(StrDeserializer::<Error>::new(value)).ok()?;
                Some(if prefix == "technology-era" {
                    Self::TechnologyEra(era)
                } else {
                    Self::CivicEra(era)
                })
            }
            "wonder" => value.parse().ok().map(Self::Wonder),
            "natural-wonder" => NaturalWonder::from_key(value).map(Self::NaturalWonder),
            "continent" => Some(Self::Continent(ContinentId(parse_number(value)?))),
            "splendid-district" => value.parse().ok().map(Self::DistrictAdjacency),
            "fully-developed-district" => value.parse().ok().map(Self::DistrictFullyDeveloped),
            "great-person" => PersonDefId::from_key(value).map(Self::GreatPerson),
            "project" => value.parse().ok().map(Self::Project),
            "unique-unit" => value.parse().ok().map(Self::UniqueUnit),
            "unique-infrastructure" => InfrastructureKind::from_wire(value).map(Self::Unique),
            "village" => Some(Self::TribalVillage(PlotId(parse_number(value)?))),
            "camp" => Some(Self::BarbarianCamp(PlotId(parse_number(value)?))),
            "met" => Some(Self::MetCivilization(PlayerId(parse_number(value)?))),
            "city-state-first-suzerain" => {
                Some(Self::CityStateFirstSuzerain(PlayerId(parse_number(value)?)))
            }
            "enemy-city-state-pacified" => {
                Some(Self::EnemyCityStatePacified(PlayerId(parse_number(value)?)))
            }
            "levied-army-stands-down" => {
                Some(Self::LeviedArmyStandsDown(PlayerId(parse_number(value)?)))
            }
            "city-state-army-levied" => {
                Some(Self::CityStateArmyLevied(PlayerId(parse_number(value)?)))
            }
            "city-state-army-levied-near-enemy" => Some(Self::CityStateArmyLeviedNearEnemy(
                PlayerId(parse_number(value)?),
            )),
            "government" => parse_number(value).map(Self::GovernmentTier),
            "population" => parse_number(value).map(Self::CityPopulation),
            "first-unit" => Some(Self::FirstUnit(FirstUnitClass::from(value))),
            "founded" => Some(Self::CityFounded(CityId(parse_number(value)?))),
            "city-on-new-continent" => Some(Self::CityOnNewContinent(CityId(parse_number(value)?))),
            "conquered" => Some(Self::CityConquered(CityId(parse_number(value)?))),
            "eliminated" => Some(Self::CivilizationEliminated(PlayerId(parse_number(value)?))),
            "city-returned" => Some(Self::CityReturnedToOriginalOwner(PlotId(parse_number(
                value,
            )?))),
            "religion-conversion-holy" => {
                Some(Self::HolyCityConverted(CityId(parse_number(value)?)))
            }
            "religion-conversion-war" => {
                Some(Self::WartimeCityConverted(CityId(parse_number(value)?)))
            }
            "emergency" => parse_number(value).map(Self::EmergencyWon),
            "alliance" => {
                let (partner, level) = value.split_once(':')?;
                Some(Self::AllianceLevel(
                    PlayerId(parse_number(partner)?),
                    parse_number(level)?,
                ))
            }
            "trading-post" => Some(Self::TradingPost(PlayerId(parse_number(value)?))),
            "trade-completed" => parse_number(value).map(Self::TradeCompleted),
            "spy-operation" => parse_number(value).map(Self::SpyOperation),
            "artifact" => parse_number(value).map(Self::Artifact),
            "kill" => parse_number(value).map(Self::UnitKilled),
            "national-park" => Some(Self::NationalPark(PlotId(parse_number(value)?))),
            "flood-prevented" => Some(Self::FloodPrevented(CityId(parse_number(value)?))),
            "volcano-settlement" => Some(Self::VolcanoSettlement(CityId(parse_number(value)?))),
            "congress" => parse_number(value).map(Self::WorldCongressResolution),
            "dedication-district" => {
                Some(Self::DedicationDistrict(DistrictId(parse_number(value)?)))
            }
            "converted" => Some(Self::FirstReligiousConversion(CityId(parse_number(value)?))),
            _ => {
                let kind = BuildingMilestone::ALL
                    .into_iter()
                    .find(|kind| kind.prefix() == prefix)?;
                let (district, building) = value.split_once(':')?;
                Some(Self::Building(
                    kind,
                    DistrictId(parse_number(district)?),
                    building.parse().ok()?,
                ))
            }
        }
    }
}

impl fmt::Display for MilestoneKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Building(category, district, kind) => {
                write!(formatter, "{}:{}:{kind}", category.prefix(), district.0)
            }
            Self::ResearchBoost(key) => match key {
                ResearchKey::Technology(id) => write!(formatter, "eureka:{id}"),
                ResearchKey::Civic(id) => write!(formatter, "inspiration:{id}"),
            },
            Self::TechnologyEra(era) => write!(formatter, "technology-era:{era:?}"),
            Self::CivicEra(era) => write!(formatter, "civic-era:{era:?}"),
            Self::Wonder(kind) => write!(formatter, "wonder:{kind}"),
            Self::NaturalWonder(wonder) => write!(formatter, "natural-wonder:{}", wonder.as_str()),
            Self::Continent(id) => write!(formatter, "continent:{}", id.0),
            Self::DistrictAdjacency(kind) => write!(formatter, "splendid-district:{kind}"),
            Self::DistrictFullyDeveloped(kind) => {
                write!(formatter, "fully-developed-district:{kind}")
            }
            Self::Project(kind) => write!(formatter, "project:{kind}"),
            Self::GreatPerson(id) => write!(formatter, "great-person:{id}"),
            Self::Unique(kind) => write!(formatter, "unique-infrastructure:{kind}"),
            Self::UniqueUnit(kind) => write!(formatter, "unique-unit:{kind}"),
            Self::TribalVillage(plot) => write!(formatter, "village:{}", plot.0),
            Self::BarbarianCamp(plot) => write!(formatter, "camp:{}", plot.0),
            Self::MetCivilization(player) => write!(formatter, "met:{}", player.0),
            Self::CityStateFirstSuzerain(city_state) => {
                write!(formatter, "city-state-first-suzerain:{}", city_state.0)
            }
            Self::EnemyCityStatePacified(city_state) => {
                write!(formatter, "enemy-city-state-pacified:{}", city_state.0)
            }
            Self::LeviedArmyStandsDown(city_state) => {
                write!(formatter, "levied-army-stands-down:{}", city_state.0)
            }
            Self::CityStateArmyLevied(city_state) => {
                write!(formatter, "city-state-army-levied:{}", city_state.0)
            }
            Self::CityStateArmyLeviedNearEnemy(city_state) => {
                write!(
                    formatter,
                    "city-state-army-levied-near-enemy:{}",
                    city_state.0
                )
            }
            Self::MetAllCivilizations => formatter.write_str("met-all"),
            Self::Circumnavigated => formatter.write_str("circumnavigation"),
            Self::ReligionFounded => formatter.write_str("religion-founded"),
            Self::ReligionCompleted => formatter.write_str("religion-completed"),
            Self::PantheonFounded => formatter.write_str("pantheon"),
            Self::GovernmentTier(tier) => write!(formatter, "government:{tier}"),
            Self::CityPopulation(population) => write!(formatter, "population:{population}"),
            Self::FirstNeighborhood => formatter.write_str("first-neighborhood"),
            Self::FirstUnit(class) => write!(formatter, "first-unit:{class}"),
            Self::FirstFormation(formation) => formatter.write_str(match formation {
                FormationKind::Corps => "first-corps",
                FormationKind::Fleet => "first-fleet",
                FormationKind::Army => "first-army",
                FormationKind::Armada => "first-armada",
            }),
            Self::CityFounded(city) => write!(formatter, "founded:{}", city.0),
            Self::CityOnNewContinent(city) => write!(formatter, "city-on-new-continent:{}", city.0),
            Self::CityConquered(city) => write!(formatter, "conquered:{}", city.0),
            Self::CivilizationEliminated(player) => write!(formatter, "eliminated:{}", player.0),
            Self::CityReturnedToOriginalOwner(plot) => {
                write!(formatter, "city-returned:{}", plot.0)
            }
            Self::HolyCityConverted(city) => {
                write!(formatter, "religion-conversion-holy:{}", city.0)
            }
            Self::WartimeCityConverted(city) => {
                write!(formatter, "religion-conversion-war:{}", city.0)
            }
            Self::EmergencyWon(id) => write!(formatter, "emergency:{id}"),
            Self::AllianceLevel(partner, level) => {
                write!(formatter, "alliance:{}:{level}", partner.0)
            }
            Self::TradingPost(player) => write!(formatter, "trading-post:{}", player.0),
            Self::TradeCompleted(route) => write!(formatter, "trade-completed:{route}"),
            Self::SpyOperation(operation) => write!(formatter, "spy-operation:{operation}"),
            Self::FirstShipwreck => formatter.write_str("first-shipwreck"),
            Self::Artifact(id) => write!(formatter, "artifact:{id}"),
            Self::UnitKilled(action) => write!(formatter, "kill:{action}"),
            Self::NationalPark(plot) => write!(formatter, "national-park:{}", plot.0),
            Self::FirstRockBandConcert => formatter.write_str("first-rock-band-concert"),
            Self::FirstSeasideResort => formatter.write_str("first-seaside-resort"),
            Self::FirstCanal => formatter.write_str("first-canal"),
            Self::FirstMountainTunnel => formatter.write_str("first-mountain-tunnel"),
            Self::FirstRailroad => formatter.write_str("first-railroad"),
            Self::FirstPower => formatter.write_str("first-power"),
            Self::FirstGreenImprovement => formatter.write_str("first-green-improvement"),
            Self::FirstImprovementAfterDisaster => {
                formatter.write_str("first-improvement-after-disaster")
            }
            Self::FloodPrevented(city) => write!(formatter, "flood-prevented:{}", city.0),
            Self::VolcanoSettlement(city) => write!(formatter, "volcano-settlement:{}", city.0),
            Self::WorldCongressResolution(session) => write!(formatter, "congress:{session}"),
            Self::DedicationDistrict(district) => {
                write!(formatter, "dedication-district:{}", district.0)
            }
            Self::FirstReligiousConversion(city) => write!(formatter, "converted:{}", city.0),
        }
    }
}

/// Scored milestones stored with typed stock identities and emitted in the
/// original lexical order of save keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Milestones {
    stock: BTreeSet<MilestoneKey>,
    other: BTreeSet<String>,
}

impl Milestones {
    pub(super) fn insert(&mut self, key: MilestoneKey) -> bool {
        self.stock.insert(key)
    }

    pub(super) fn extend(&mut self, keys: impl IntoIterator<Item = MilestoneKey>) {
        for key in keys {
            self.insert(key);
        }
    }

    /// Insert a serialized milestone key, including unrecognized legacy keys.
    pub fn insert_other(&mut self, key: String) -> bool {
        if let Some(kind) = MilestoneKey::from_wire(&key) {
            self.insert(kind)
        } else {
            self.other.insert(key)
        }
    }

    pub fn other_keys(&self) -> impl Iterator<Item = &str> {
        self.other.iter().map(String::as_str)
    }

    /// Look up a serialized milestone key. Gameplay callers use typed keys.
    pub fn contains(&self, key: &str) -> bool {
        self.other.contains(key)
            || MilestoneKey::from_wire(key).is_some_and(|kind| self.contains_key(&kind))
    }

    pub(super) fn contains_key(&self, key: &MilestoneKey) -> bool {
        self.stock.contains(key)
    }

    pub(crate) fn has_circumnavigated(&self) -> bool {
        self.contains_key(&MilestoneKey::Circumnavigated)
    }

    pub(crate) fn has_connected_railroad(&self) -> bool {
        self.contains_key(&MilestoneKey::FirstRailroad)
    }

    pub fn contains_unique(&self, kind: InfrastructureKind) -> bool {
        self.stock.contains(&MilestoneKey::Unique(kind))
    }

    pub fn contains_project(&self, kind: ProjectKind) -> bool {
        self.stock.contains(&MilestoneKey::Project(kind))
    }

    pub fn contains_wonder(&self, kind: WonderKind) -> bool {
        self.stock.contains(&MilestoneKey::Wonder(kind))
    }

    pub fn len(&self) -> usize {
        self.stock.len() + self.other.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stock.is_empty() && self.other.is_empty()
    }

    pub fn clear(&mut self) {
        self.stock.clear();
        self.other.clear();
    }
}

impl Serialize for Milestones {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.other
            .iter()
            .cloned()
            .chain(self.stock.iter().map(ToString::to_string))
            .collect::<BTreeSet<_>>()
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Milestones {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut milestones = Self::default();
        for key in BTreeSet::<String>::deserialize(deserializer)? {
            if let Some(kind) = MilestoneKey::from_wire(&key) {
                milestones.stock.insert(kind);
            } else if key.starts_with("great-person:") {
                return Err(serde::de::Error::custom(format!(
                    "unknown Great Person milestone: {key}"
                )));
            } else {
                milestones.other.insert(key);
            }
        }
        Ok(milestones)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::{Event, HistoricMoment, historic_moment};
    use crate::model::Game;
    use crate::research::membership::TechnologyId;
    use crate::rules::Ruleset;
    use crate::setup::{GameConfig, new_game};

    #[test]
    fn stock_milestones_keep_legacy_lexical_save_representation() {
        let wire = r#"["eureka:pottery","great-person:artemisia","project:launch_earth_satellite","science-building:2:library","unique-infrastructure:madrasa","unique-infrastructure:mission","wonder:great_library"]"#;
        let mut ledger: Milestones = serde_json::from_str(wire).unwrap();
        assert!(!ledger.insert(MilestoneKey::Building(
            BuildingMilestone::Science,
            DistrictId(2),
            BuildingKind::Library
        )));
        assert!(
            !ledger.insert(MilestoneKey::Unique(InfrastructureKind::Building(
                BuildingKind::Madrasa
            )))
        );
        assert!(
            !ledger.insert(MilestoneKey::Unique(InfrastructureKind::Improvement(
                ImprovementKind::Mission
            )))
        );
        assert!(!ledger.insert(MilestoneKey::Wonder(WonderKind::GreatLibrary)));
        assert!(!ledger.insert(MilestoneKey::Project(ProjectKind::LaunchEarthSatellite)));
        assert!(!ledger.insert(MilestoneKey::GreatPerson(PersonDefId::Artemisia)));
        assert!(!ledger.insert(MilestoneKey::ResearchBoost(TechnologyId::Pottery.into())));
        assert_eq!(serde_json::to_string(&ledger).unwrap(), wire);
    }

    #[test]
    fn discovery_district_and_era_keys_keep_legacy_snapshot_order_and_deduplication() {
        let wire = r#"["civic-era:Medieval","continent:02","continent:10","continent:2","fully-developed-district:encampment","natural-wonder:delicate_arch","pantheon","splendid-district:commercial_hub","technology-era:Medieval"]"#;
        let mut ledger: Milestones = serde_json::from_str(wire).unwrap();
        for kind in [
            MilestoneKey::CivicEra(Era::Medieval),
            MilestoneKey::Continent(ContinentId(10)),
            MilestoneKey::Continent(ContinentId(2)),
            MilestoneKey::DistrictFullyDeveloped(DistrictKind::Encampment),
            MilestoneKey::NaturalWonder(NaturalWonder::DelicateArch),
            MilestoneKey::DistrictAdjacency(DistrictKind::CommercialHub),
            MilestoneKey::TechnologyEra(Era::Medieval),
        ] {
            assert!(!ledger.insert(kind));
        }
        assert_eq!(serde_json::to_string(&ledger).unwrap(), wire);
    }

    #[test]
    fn object_and_one_off_milestones_read_exact_legacy_keys() {
        let cases = [
            ("village:10", MilestoneKey::TribalVillage(PlotId(10))),
            ("village:2", MilestoneKey::TribalVillage(PlotId(2))),
            ("camp:9", MilestoneKey::BarbarianCamp(PlotId(9))),
            ("circumnavigation", MilestoneKey::Circumnavigated),
            ("first-railroad", MilestoneKey::FirstRailroad),
            ("met:4", MilestoneKey::MetCivilization(PlayerId(4))),
            (
                "city-state-first-suzerain:4",
                MilestoneKey::CityStateFirstSuzerain(PlayerId(4)),
            ),
            (
                "city-state-army-levied:4",
                MilestoneKey::CityStateArmyLevied(PlayerId(4)),
            ),
            (
                "city-state-army-levied-near-enemy:4",
                MilestoneKey::CityStateArmyLeviedNearEnemy(PlayerId(4)),
            ),
            ("founded:4", MilestoneKey::CityFounded(CityId(4))),
            (
                "city-returned:4",
                MilestoneKey::CityReturnedToOriginalOwner(PlotId(4)),
            ),
            (
                "religion-conversion-war:4",
                MilestoneKey::WartimeCityConverted(CityId(4)),
            ),
            (
                "religion-conversion-holy:4",
                MilestoneKey::HolyCityConverted(CityId(4)),
            ),
            (
                "first-fleet",
                MilestoneKey::FirstFormation(FormationKind::Fleet),
            ),
            (
                "first-unit:strategic:iron",
                MilestoneKey::FirstUnit(FirstUnitClass::Strategic(ResourceKind::Iron)),
            ),
            (
                "alliance:4294967295:255",
                MilestoneKey::AllianceLevel(PlayerId(u32::MAX), u8::MAX),
            ),
            (
                "trade-completed:18446744073709551615",
                MilestoneKey::TradeCompleted(u64::MAX),
            ),
            (
                "dedication-district:4",
                MilestoneKey::DedicationDistrict(DistrictId(4)),
            ),
            (
                "converted:4",
                MilestoneKey::FirstReligiousConversion(CityId(4)),
            ),
        ];
        let mut wire_keys = cases.each_ref().map(|(key, _)| *key);
        let wire = serde_json::to_string(&wire_keys).unwrap();
        let mut ledger: Milestones = serde_json::from_str(&wire).unwrap();
        for (wire_key, key) in cases {
            assert!(ledger.contains_key(&key));
            assert!(!ledger.insert(key));
            assert!(ledger.contains(wire_key));
        }
        assert!(ledger.has_circumnavigated());
        assert!(ledger.has_connected_railroad());

        wire_keys.sort_unstable();
        assert_eq!(
            serde_json::to_string(&ledger).unwrap(),
            serde_json::to_string(&wire_keys).unwrap(),
        );
    }

    #[test]
    fn noncanonical_numbers_and_unknown_keys_survive_verbatim() {
        let wire = concat!(
            r#"["alliance:1:03","alliance:01:3","camp:+2","camp:02","camp:4294967296","#,
            r#""first-railroad:0","government:256","modded:claim","science-building:02:library","#,
            r#""trade-completed:18446744073709551616"]"#,
        );
        let mut expected: Vec<String> = serde_json::from_str(wire).unwrap();
        let mut ledger: Milestones = serde_json::from_str(wire).unwrap();
        assert!(ledger.stock.is_empty());
        assert_eq!(ledger.other_keys().count(), expected.len());

        assert!(ledger.insert(MilestoneKey::BarbarianCamp(PlotId(2))));
        assert!(ledger.insert(MilestoneKey::AllianceLevel(PlayerId(1), 3)));
        assert!(ledger.insert(MilestoneKey::FirstRailroad));
        for key in ["camp:2", "alliance:1:3", "first-railroad"] {
            assert!(!ledger.insert_other(key.to_owned()));
            expected.push(key.to_owned());
        }
        expected.sort_unstable();
        assert_eq!(
            serde_json::to_string(&ledger).unwrap(),
            serde_json::to_string(&expected).unwrap(),
        );
    }

    #[test]
    fn old_game_history_preserves_world_firsts_one_offs_and_recurring_awards() {
        let mut game = new_game(
            &Ruleset::stock(),
            GameConfig {
                width: 24,
                height: 16,
                major_players: 2,
                city_states: 0,
                natural_wonder_pool: Some(Vec::new()),
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap();
        let actor = PlayerId(0);
        let other = PlayerId(1);
        let old_ledger =
            r#"["religion-conversion-holy:2","religion-conversion-war:2","village:2"]"#;
        let state = &mut game.systems.environment;
        state.world_firsts =
            serde_json::from_str(r#"["first-shipwreck","first-unit:air"]"#).unwrap();
        state
            .historic_moments
            .insert(actor, serde_json::from_str(old_ledger).unwrap());

        let saved = serde_json::to_string(&game).unwrap();
        let mut reloaded: Game = serde_json::from_str(&saved).unwrap();
        reloaded.systems.environment.events.clear();

        for plot in [PlotId(2), PlotId(10), PlotId(10)] {
            historic_moment(&mut reloaded, actor, HistoricMoment::TribalVillage { plot });
        }
        for player in [actor, actor, other] {
            historic_moment(&mut reloaded, player, HistoricMoment::FirstShipwreck);
        }
        for class in [
            FirstUnitClass::Air,
            FirstUnitClass::Air,
            FirstUnitClass::Strategic(ResourceKind::Iron),
        ] {
            historic_moment(&mut reloaded, actor, HistoricMoment::FirstUnit { class });
        }
        for holy_city in [true, false, false] {
            historic_moment(
                &mut reloaded,
                actor,
                HistoricMoment::ReligionConversion {
                    city: CityId(2),
                    holy_city,
                    during_war: !holy_city,
                },
            );
        }
        let awards: Vec<_> = reloaded
            .systems
            .environment
            .events
            .iter()
            .filter_map(|event| match event {
                Event::EraScore {
                    player,
                    points,
                    reason,
                } => Some((*player, *points, reason.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(
            awards,
            [
                (actor, 1, "village:10"),
                (actor, 2, "first-shipwreck"),
                (other, 2, "first-shipwreck"),
                (actor, 3, "first-unit:air"),
                (actor, 2, "first-unit:strategic:iron"),
                (actor, 3, "religion-conversion-war:2"),
                (actor, 3, "religion-conversion-war:2"),
            ],
        );
    }

    #[test]
    fn historic_moment_payloads_keep_legacy_wire_values() {
        for (wire, moment) in [
            (
                r#"{"NaturalWonder":{"key":"delicate_arch"}}"#,
                HistoricMoment::NaturalWonder {
                    key: NaturalWonder::DelicateArch,
                },
            ),
            (
                r#"{"FirstUnit":{"class":"sea"}}"#,
                HistoricMoment::FirstUnit {
                    class: FirstUnitClass::Sea,
                },
            ),
            (
                r#"{"FirstUnit":{"class":"strategic:iron"}}"#,
                HistoricMoment::FirstUnit {
                    class: FirstUnitClass::Strategic(ResourceKind::Iron),
                },
            ),
            (
                r#"{"FirstUnit":{"class":"strategic:modded:resource"}}"#,
                HistoricMoment::FirstUnit {
                    class: "strategic:modded:resource".into(),
                },
            ),
            (
                r#"{"Continent":{"id":10}}"#,
                HistoricMoment::Continent {
                    id: ContinentId(10),
                },
            ),
            (
                r#"{"DistrictAdjacency":{"city":2,"kind":"commercial_hub","adjacency":4}}"#,
                HistoricMoment::DistrictAdjacency {
                    city: CityId(2),
                    kind: DistrictKind::CommercialHub,
                    adjacency: 4,
                },
            ),
        ] {
            assert_eq!(
                serde_json::from_str::<HistoricMoment>(wire).unwrap(),
                moment
            );
            assert_eq!(serde_json::to_string(&moment).unwrap(), wire);
        }
        // The geographic wonder record and the moment have separate wire conventions.
        assert_eq!(
            serde_json::to_string(&NaturalWonder::DelicateArch).unwrap(),
            r#""DelicateArch""#,
        );
    }
}
