use crate::{
    model::{BuildingKind, ImprovementKind, Key, UnitKind},
    rules::{CivilizationKind, LeaderKind, stock_kinds::KindMap},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContentKind {
    Unit,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UniqueContent {
    /// False for generated-only units requiring a separate creation method.
    pub constructible: bool,
    pub kind: ContentKind,
    pub civilization: Option<CivilizationKind>,
    pub leader: Option<LeaderKind>,
    pub replaces: Option<UnitKind>,
}
/// A building only its civilization or leader may construct.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UniqueBuilding {
    pub constructible: bool,
    pub civilization: Option<CivilizationKind>,
    pub leader: Option<LeaderKind>,
    pub replaces: Option<BuildingKind>,
}

/// An improvement only its civilization or leader may construct.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UniqueImprovement {
    pub constructible: bool,
    pub civilization: Option<CivilizationKind>,
    pub leader: Option<LeaderKind>,
    pub replaces: Option<ImprovementKind>,
}

/// Unique declarations split by identity domain in memory and stored in the
/// original mixed map on the wire.
#[derive(Clone, Debug, Default)]
pub struct UniqueContentCatalog {
    pub items: KindMap<UnitKind, UniqueContent>,
    pub buildings: KindMap<BuildingKind, UniqueBuilding>,
    pub improvements: KindMap<ImprovementKind, UniqueImprovement>,
}

impl Serialize for UniqueContentCatalog {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Declaration<'a> {
            constructible: bool,
            kind: UniqueKind,
            civilization: Option<CivilizationKind>,
            leader: Option<LeaderKind>,
            replaces: Option<&'a str>,
        }

        let units = self.items.iter().map(|(key, unique)| {
            (
                key.as_str(),
                Declaration {
                    constructible: unique.constructible,
                    kind: UniqueKind::Unit,
                    civilization: unique.civilization,
                    leader: unique.leader,
                    replaces: unique.replaces.map(UnitKind::as_str),
                },
            )
        });
        let buildings = self.buildings.iter().map(|(kind, unique)| {
            (
                kind.as_str(),
                Declaration {
                    constructible: unique.constructible,
                    kind: UniqueKind::Building,
                    civilization: unique.civilization,
                    leader: unique.leader,
                    replaces: unique.replaces.map(BuildingKind::as_str),
                },
            )
        });
        let improvements = self.improvements.iter().map(|(kind, unique)| {
            (
                kind.as_str(),
                Declaration {
                    constructible: unique.constructible,
                    kind: UniqueKind::Improvement,
                    civilization: unique.civilization,
                    leader: unique.leader,
                    replaces: unique.replaces.map(ImprovementKind::as_str),
                },
            )
        });
        let mut entries = BTreeMap::new();
        for (key, unique) in units.chain(buildings).chain(improvements) {
            if entries.insert(key, unique).is_some() {
                return Err(serde::ser::Error::custom(format!(
                    "duplicate unique content key {key}"
                )));
            }
        }
        entries.serialize(serializer)
    }
}

#[derive(Serialize, Deserialize)]
enum UniqueKind {
    Unit,
    Building,
    Improvement,
}

#[derive(Deserialize)]
struct Declaration {
    constructible: bool,
    kind: UniqueKind,
    civilization: Option<CivilizationKind>,
    leader: Option<LeaderKind>,
    replaces: Option<Key>,
}

impl<'de> Deserialize<'de> for UniqueContentCatalog {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entries = BTreeMap::<Key, Declaration>::deserialize(deserializer)?;
        let mut catalog = Self::default();
        for (key, unique) in entries {
            match unique.kind {
                UniqueKind::Unit => {
                    catalog.items.insert(
                        key.parse().map_err(serde::de::Error::custom)?,
                        UniqueContent {
                            constructible: unique.constructible,
                            kind: ContentKind::Unit,
                            civilization: unique.civilization,
                            leader: unique.leader,
                            replaces: unique
                                .replaces
                                .as_deref()
                                .map(str::parse)
                                .transpose()
                                .map_err(serde::de::Error::custom)?,
                        },
                    );
                }
                UniqueKind::Building => {
                    catalog.buildings.insert(
                        key.parse().map_err(serde::de::Error::custom)?,
                        UniqueBuilding {
                            constructible: unique.constructible,
                            civilization: unique.civilization,
                            leader: unique.leader,
                            replaces: unique
                                .replaces
                                .as_deref()
                                .map(str::parse)
                                .transpose()
                                .map_err(serde::de::Error::custom)?,
                        },
                    );
                }
                UniqueKind::Improvement => {
                    catalog.improvements.insert(
                        key.parse().map_err(serde::de::Error::custom)?,
                        UniqueImprovement {
                            constructible: unique.constructible,
                            civilization: unique.civilization,
                            leader: unique.leader,
                            replaces: unique
                                .replaces
                                .as_deref()
                                .map(str::parse)
                                .transpose()
                                .map_err(serde::de::Error::custom)?,
                        },
                    );
                }
            }
        }
        Ok(catalog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_building_declarations_round_trip_original_mixed_map() {
        let wire = concat!(
            r#"{"archer":{"constructible":false,"kind":"Unit","civilization":null,"leader":null,"replaces":null},"#,
            r#""madrasa":{"constructible":true,"kind":"Building","civilization":"arabia","leader":null,"replaces":"university"},"#,
            r#""ziggurat":{"constructible":true,"kind":"Improvement","civilization":"sumeria","leader":null,"replaces":null}}"#,
        );
        let catalog: UniqueContentCatalog = serde_json::from_str(wire).unwrap();
        assert_eq!(
            catalog.buildings[BuildingKind::Madrasa].replaces,
            Some(BuildingKind::University)
        );
        assert_eq!(catalog.items[UnitKind::Archer].kind, ContentKind::Unit);
        assert!(catalog.improvements[ImprovementKind::Ziggurat].constructible);
        assert_eq!(serde_json::to_string(&catalog).unwrap(), wire);
        assert!(
            serde_json::from_str::<UniqueContentCatalog>(
                &wire.replace("madrasa", "authored_academy")
            )
            .is_err()
        );
    }
}
