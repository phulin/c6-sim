use crate::culture::PersonDefId;
use crate::ids::DistrictId;
use crate::model::{BuildingKind, DistrictKind, ImprovementKind, ProjectKind, UnitKind, WonderKind};
use crate::research::ResearchKey;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{collections::BTreeSet, fmt};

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
pub(super) enum StockMilestone {
    ResearchBoost(ResearchKey),
    Building(BuildingMilestone, DistrictId, BuildingKind),
    Wonder(WonderKind),
    Project(ProjectKind),
    GreatPerson(PersonDefId),
    Unique(InfrastructureKind),
    UniqueUnit(UnitKind),
}

impl StockMilestone {
    fn from_wire(key: &str) -> Option<Self> {
        let (prefix, value) = key.split_once(':')?;
        match prefix {
            "eureka" => value
                .parse()
                .ok()
                .map(|id| Self::ResearchBoost(ResearchKey::Technology(id))),
            "inspiration" => value
                .parse()
                .ok()
                .map(|id| Self::ResearchBoost(ResearchKey::Civic(id))),
            "wonder" => value.parse().ok().map(Self::Wonder),
            "great-person" => PersonDefId::from_key(value).map(Self::GreatPerson),
            "project" => value.parse().ok().map(Self::Project),
            "unique-unit" => value.parse().ok().map(Self::UniqueUnit),
            "unique-infrastructure" => InfrastructureKind::from_wire(value).map(Self::Unique),
            _ => {
                let kind = BuildingMilestone::ALL
                    .into_iter()
                    .find(|kind| kind.prefix() == prefix)?;
                let (district, building) = value.split_once(':')?;
                Some(Self::Building(
                    kind,
                    DistrictId(district.parse().ok()?),
                    building.parse().ok()?,
                ))
            }
        }
    }
}

impl fmt::Display for StockMilestone {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Building(category, district, kind) => {
                write!(formatter, "{}:{}:{kind}", category.prefix(), district.0)
            }
            Self::ResearchBoost(key) => match key {
                ResearchKey::Technology(id) => write!(formatter, "eureka:{id}"),
                ResearchKey::Civic(id) => write!(formatter, "inspiration:{id}"),
            },
            Self::Wonder(kind) => write!(formatter, "wonder:{kind}"),
            Self::Project(kind) => write!(formatter, "project:{kind}"),
            Self::GreatPerson(id) => write!(formatter, "great-person:{id}"),
            Self::Unique(kind) => write!(formatter, "unique-infrastructure:{kind}"),
            Self::UniqueUnit(kind) => write!(formatter, "unique-unit:{kind}"),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum MilestoneKey {
    Stock(StockMilestone),
    Other(String),
}

impl MilestoneKey {
    pub(super) fn research_boost(key: ResearchKey) -> Self {
        Self::Stock(StockMilestone::ResearchBoost(key))
    }

    pub(super) fn building(
        category: BuildingMilestone,
        district: DistrictId,
        kind: BuildingKind,
    ) -> Self {
        Self::Stock(StockMilestone::Building(category, district, kind))
    }

    pub(super) fn wonder(kind: WonderKind) -> Self {
        Self::Stock(StockMilestone::Wonder(kind))
    }

    pub(super) fn unique(kind: InfrastructureKind) -> Self {
        Self::Stock(StockMilestone::Unique(kind))
    }

    pub(super) fn unique_unit(kind: UnitKind) -> Self {
        Self::Stock(StockMilestone::UniqueUnit(kind))
    }

    pub(super) fn project(kind: ProjectKind) -> Self {
        Self::Stock(StockMilestone::Project(kind))
    }

    pub(super) fn great_person(id: PersonDefId) -> Self {
        Self::Stock(StockMilestone::GreatPerson(id))
    }

    pub(super) fn other(key: String) -> Self {
        Self::Other(key)
    }
}

impl fmt::Display for MilestoneKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stock(kind) => kind.fmt(formatter),
            Self::Other(key) => formatter.write_str(key),
        }
    }
}

/// Scored milestones stored with typed stock identities and emitted in the
/// original lexical order of save keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Milestones {
    stock: BTreeSet<StockMilestone>,
    other: BTreeSet<String>,
}

impl Milestones {
    pub(super) fn insert(&mut self, key: MilestoneKey) -> bool {
        match key {
            MilestoneKey::Stock(kind) => self.stock.insert(kind),
            MilestoneKey::Other(key) => self.other.insert(key),
        }
    }

    pub(super) fn extend(&mut self, keys: impl IntoIterator<Item = MilestoneKey>) {
        for key in keys {
            self.insert(key);
        }
    }

    pub fn insert_other(&mut self, key: String) -> bool {
        self.other.insert(key)
    }

    pub fn other_keys(&self) -> impl Iterator<Item = &str> {
        self.other.iter().map(String::as_str)
    }

    pub fn contains(&self, other: &str) -> bool {
        self.other.contains(other)
    }

    pub fn contains_unique(&self, kind: InfrastructureKind) -> bool {
        self.stock.contains(&StockMilestone::Unique(kind))
    }

    pub fn contains_project(&self, kind: ProjectKind) -> bool {
        self.stock.contains(&StockMilestone::Project(kind))
    }

    pub fn contains_wonder(&self, kind: WonderKind) -> bool {
        self.stock.contains(&StockMilestone::Wonder(kind))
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
            if let Some(kind) = StockMilestone::from_wire(&key) {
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
    use crate::research::membership::TechnologyId;

    #[test]
    fn stock_milestones_keep_legacy_lexical_save_representation() {
        let wire = r#"["eureka:pottery","great-person:artemisia","project:launch_earth_satellite","science-building:2:library","unique-infrastructure:madrasa","unique-infrastructure:mission","wonder:great_library"]"#;
        let mut ledger: Milestones = serde_json::from_str(wire).unwrap();
        assert!(!ledger.insert(MilestoneKey::building(
            BuildingMilestone::Science,
            DistrictId(2),
            BuildingKind::Library
        )));
        assert!(
            !ledger.insert(MilestoneKey::unique(InfrastructureKind::Building(
                BuildingKind::Madrasa
            )))
        );
        assert!(
            !ledger.insert(MilestoneKey::unique(InfrastructureKind::Improvement(
                ImprovementKind::Mission
            )))
        );
        assert!(!ledger.insert(MilestoneKey::wonder(WonderKind::GreatLibrary)));
        assert!(!ledger.insert(MilestoneKey::project(ProjectKind::LaunchEarthSatellite)));
        assert!(!ledger.insert(MilestoneKey::great_person(PersonDefId::Artemisia)));
        assert!(!ledger.insert(MilestoneKey::research_boost(TechnologyId::Pottery.into())));
        assert_eq!(serde_json::to_string(&ledger).unwrap(), wire);
    }
}
