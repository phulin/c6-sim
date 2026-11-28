use crate::{
    model::{BuildingKind, Key},
    rules::stock_kinds::KindMap,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContentKind {
    Unit,
    Improvement,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UniqueContent {
    /// False for generated-only units or improvements requiring an unimplemented creation method.
    pub constructible: bool,
    pub kind: ContentKind,
    pub civilization: Option<Key>,
    pub leader: Option<Key>,
    pub replaces: Option<Key>,
}
/// A building only its civilization or leader may construct.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UniqueBuilding {
    pub constructible: bool,
    pub civilization: Option<Key>,
    pub leader: Option<Key>,
    pub replaces: Option<BuildingKind>,
}

/// Unique declarations split by identity domain in memory and stored in the
/// original mixed map on the wire.
#[derive(Clone, Debug, Default)]
pub struct UniqueContentCatalog {
    pub items: BTreeMap<Key, UniqueContent>,
    pub buildings: KindMap<BuildingKind, UniqueBuilding>,
}

impl Serialize for UniqueContentCatalog {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;

        let mut map = serializer.serialize_map(Some(self.items.len() + self.buildings.len()))?;
        let mut items = self.items.iter().peekable();
        for (kind, unique) in self.buildings.iter() {
            let key = kind.as_str();
            while items.peek().is_some_and(|(name, _)| name.as_str() < key) {
                let (name, item) = items.next().expect("peeked unique declaration");
                map.serialize_entry(name, item)?;
            }
            if items.peek().is_some_and(|(name, _)| name.as_str() == key) {
                return Err(serde::ser::Error::custom(format!(
                    "duplicate unique content key {key}"
                )));
            }

            #[derive(Serialize)]
            struct BuildingDeclaration<'a> {
                constructible: bool,
                kind: UniqueKind,
                civilization: &'a Option<Key>,
                leader: &'a Option<Key>,
                replaces: Option<BuildingKind>,
            }

            map.serialize_entry(
                key,
                &BuildingDeclaration {
                    constructible: unique.constructible,
                    kind: UniqueKind::Building,
                    civilization: &unique.civilization,
                    leader: &unique.leader,
                    replaces: unique.replaces,
                },
            )?;
        }
        for (key, item) in items {
            map.serialize_entry(key, item)?;
        }
        map.end()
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
    civilization: Option<Key>,
    leader: Option<Key>,
    replaces: Option<Key>,
}

impl<'de> Deserialize<'de> for UniqueContentCatalog {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entries = BTreeMap::<Key, Declaration>::deserialize(deserializer)?;
        let mut catalog = Self::default();
        for (key, unique) in entries {
            let item_kind = match unique.kind {
                UniqueKind::Unit => Some(ContentKind::Unit),
                UniqueKind::Improvement => Some(ContentKind::Improvement),
                UniqueKind::Building => None,
            };
            if let Some(kind) = item_kind {
                catalog.items.insert(
                    key,
                    UniqueContent {
                        constructible: unique.constructible,
                        kind,
                        civilization: unique.civilization,
                        leader: unique.leader,
                        replaces: unique.replaces,
                    },
                );
                continue;
            }
            let kind = key.parse().map_err(serde::de::Error::custom)?;
            let replaces = unique
                .replaces
                .as_deref()
                .map(str::parse)
                .transpose()
                .map_err(serde::de::Error::custom)?;
            catalog.buildings.insert(
                kind,
                UniqueBuilding {
                    constructible: unique.constructible,
                    civilization: unique.civilization,
                    leader: unique.leader,
                    replaces,
                },
            );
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
            r#"{"alp":{"constructible":false,"kind":"Unit","civilization":null,"leader":null,"replaces":null},"#,
            r#""madrasa":{"constructible":true,"kind":"Building","civilization":"arabia","leader":null,"replaces":"university"},"#,
            r#""ziggurat":{"constructible":true,"kind":"Improvement","civilization":"sumeria","leader":null,"replaces":null}}"#,
        );
        let catalog: UniqueContentCatalog = serde_json::from_str(wire).unwrap();
        assert_eq!(
            catalog.buildings[BuildingKind::Madrasa].replaces,
            Some(BuildingKind::University)
        );
        assert_eq!(catalog.items["alp"].kind, ContentKind::Unit);
        assert_eq!(catalog.items["ziggurat"].kind, ContentKind::Improvement);
        assert_eq!(serde_json::to_string(&catalog).unwrap(), wire);
        assert!(
            serde_json::from_str::<UniqueContentCatalog>(
                &wire.replace("madrasa", "authored_academy")
            )
            .is_err()
        );
    }
}
