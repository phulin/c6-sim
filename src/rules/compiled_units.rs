//! Dense unit identities scoped to one installed ruleset.
use super::{Ruleset, UnitDef};
use crate::{
    civilization::{self, ContentKind, UniqueContent},
    model::{Key, Player},
    unit_economy,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    cell::OnceCell,
    cmp::Ordering,
    fmt,
    hash::{Hash, Hasher},
    ops::Deref,
    sync::Arc,
};

/// An ordinal in the installed unit catalog's lexical key order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct UnitTypeId(usize);

/// A unit's ruleset key. Managed games share the installed unit key table.
#[derive(Clone)]
pub struct UnitKind(UnitKindRepr);

#[derive(Clone)]
enum UnitKindRepr {
    Named(Box<str>),
    Bound {
        names: Arc<UnitTypeNames>,
        id: UnitTypeId,
    },
}

impl UnitKind {
    pub fn as_str(&self) -> &str {
        match &self.0 {
            UnitKindRepr::Named(key) => key,
            UnitKindRepr::Bound { names, id } => &names.keys[id.0],
        }
    }

    fn bound_id(&self, domain: &Arc<UnitTypeNames>) -> Option<UnitTypeId> {
        match &self.0 {
            UnitKindRepr::Bound { names, id } if Arc::ptr_eq(names, domain) => Some(*id),
            _ => None,
        }
    }

    pub(crate) fn bind(&mut self, names: &Arc<UnitTypeNames>) {
        if self.bound_id(names).is_some() {
            return;
        }
        if let Some(id) = names.resolve(self.as_str()) {
            self.0 = UnitKindRepr::Bound {
                names: Arc::clone(names),
                id,
            };
        } else if matches!(self.0, UnitKindRepr::Bound { .. }) {
            *self = self.as_str().into();
        }
    }
}

impl Default for UnitKind {
    fn default() -> Self {
        "".into()
    }
}

impl Deref for UnitKind {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl From<Key> for UnitKind {
    fn from(key: Key) -> Self {
        Self(UnitKindRepr::Named(key.into_boxed_str()))
    }
}

impl From<&str> for UnitKind {
    fn from(key: &str) -> Self {
        Self(UnitKindRepr::Named(key.into()))
    }
}

impl fmt::Debug for UnitKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), formatter)
    }
}

impl fmt::Display for UnitKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl PartialEq for UnitKind {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl PartialEq<&str> for UnitKind {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<Key> for UnitKind {
    fn eq(&self, other: &Key) -> bool {
        self.as_str() == other
    }
}

impl Eq for UnitKind {}

impl Ord for UnitKind {
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialOrd for UnitKind {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Hash for UnitKind {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl Serialize for UnitKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for UnitKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Into::into)
    }
}

#[derive(Debug)]
pub(crate) struct UnitTypeNames {
    keys: Box<[Key]>,
}

impl UnitTypeNames {
    pub(crate) fn new(rules: &Ruleset) -> Arc<Self> {
        Arc::new(Self {
            keys: rules.units.keys().cloned().collect(),
        })
    }

    pub(crate) fn matches(&self, rules: &Ruleset) -> bool {
        self.keys.len() == rules.units.len() && self.keys.iter().eq(rules.units.keys())
    }

    fn resolve(&self, key: &str) -> Option<UnitTypeId> {
        self.keys
            .binary_search_by(|probe| probe.as_str().cmp(key))
            .ok()
            .map(UnitTypeId)
    }

    pub(crate) fn kind(self: &Arc<Self>, key: &str) -> UnitKind {
        self.resolve(key).map_or_else(
            || key.into(),
            |id| {
                UnitKind(UnitKindRepr::Bound {
                    names: Arc::clone(self),
                    id,
                })
            },
        )
    }
}

pub(crate) struct CompiledUnits<'r> {
    names: Arc<UnitTypeNames>,
    entries: Vec<UnitType<'r>>,
}

pub(crate) struct UnitType<'r> {
    pub(crate) key: &'r str,
    pub(crate) definition: &'r UnitDef,
    unique: Option<&'r UniqueContent>,
    replacements: Vec<(Option<UnitTypeId>, &'r UniqueContent)>,
}

impl<'r> CompiledUnits<'r> {
    #[cfg(test)]
    pub(crate) fn new(rules: &'r Ruleset) -> Self {
        Self::with_names(rules, UnitTypeNames::new(rules))
    }

    pub(crate) fn with_names(rules: &'r Ruleset, names: Arc<UnitTypeNames>) -> Self {
        let names = if names.matches(rules) {
            names
        } else {
            UnitTypeNames::new(rules)
        };
        let mut units = Self {
            names,
            entries: rules
                .units
                .iter()
                .map(|(key, definition)| UnitType {
                    key,
                    definition,
                    unique: None,
                    replacements: Vec::new(),
                })
                .collect(),
        };
        for (key, unique) in &rules.unique_content {
            if unique.kind != ContentKind::Unit {
                continue;
            }
            let id = units.resolve(key);
            if let Some(id) = id {
                units.entries[id.0].unique = Some(unique);
            }
            let Some(base) = unique
                .replaces
                .as_deref()
                .and_then(|base| units.resolve(base))
            else {
                continue;
            };
            let base = &mut units.entries[base.0];
            base.replacements.push((id, unique));
        }
        units
    }

    pub(crate) fn resolve(&self, key: &str) -> Option<UnitTypeId> {
        self.names.resolve(key)
    }

    pub(crate) fn get(&self, id: UnitTypeId) -> Option<&UnitType<'r>> {
        self.entries.get(id.0)
    }

    pub(crate) fn definition_for(&self, kind: &UnitKind) -> Option<&'r UnitDef> {
        let id = kind
            .bound_id(&self.names)
            .or_else(|| self.resolve(kind.as_str()))?;
        Some(self.get(id)?.definition)
    }

    fn iter(&self) -> impl Iterator<Item = (UnitTypeId, &UnitType<'r>)> {
        self.entries
            .iter()
            .enumerate()
            .map(|(i, unit)| (UnitTypeId(i), unit))
    }
}

impl UnitType<'_> {
    fn available_to(&self, id: UnitTypeId, player: &Player) -> bool {
        self.unique
            .is_none_or(|unique| unique.constructible && civilization::owns(player, unique))
            && self
                .replacements
                .iter()
                .find(|(_, unique)| civilization::owns(player, unique))
                .is_none_or(|(replacement, _)| *replacement == Some(id))
    }
}

/// Shares the eligible unit identities across construction facts and action
/// discovery for a single decision. There is no cache across game changes.
pub(crate) struct ConstructionUnitCatalog<'a, 'r> {
    rules: &'a CompiledUnits<'r>,
    eligible: OnceCell<Vec<UnitTypeId>>,
}

impl<'a, 'r> ConstructionUnitCatalog<'a, 'r> {
    pub(crate) fn new(rules: &'a CompiledUnits<'r>) -> Self {
        Self {
            rules,
            eligible: OnceCell::new(),
        }
    }

    /// The construction facts and actions use the same observed player, including
    /// its current luxury availability.
    pub(crate) fn eligible(&self, player: &Player) -> impl Iterator<Item = (&'r str, &'r UnitDef)> {
        self.eligible
            .get_or_init(|| {
                self.rules
                    .iter()
                    .filter(|(id, unit)| {
                        unit_economy::can_recruit_definition(player, unit.definition, || {
                            unit.available_to(*id, player)
                        })
                    })
                    .map(|(id, _)| id)
                    .collect()
            })
            .iter()
            .map(|id| {
                let unit = self
                    .rules
                    .get(*id)
                    .expect("eligible unit in installed catalog");
                (unit.key, unit.definition)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        civilization::ContentAccess,
        model::{Unit, UnitStore},
    };
    use std::collections::HashSet;

    #[test]
    fn bound_kinds_use_checked_domains_and_keep_lexical_identity() {
        let rules_with_keys = |keys: &[&str]| Ruleset {
            units: keys
                .iter()
                .map(|&key| (key.into(), UnitDef::default()))
                .collect(),
            ..Ruleset::default()
        };
        let first = rules_with_keys(&["before", "shared"]);
        let second = rules_with_keys(&["shared", "wrong"]);
        let mut units = UnitStore::new();
        let first_names = units.bind_types(&first);
        let unit = units.insert(Unit {
            kind: "shared".into(),
            ..Unit::default()
        });
        let bound = units.get(unit).unwrap().kind.clone();
        let named = UnitKind::from("shared");
        assert_eq!(bound.bound_id(&first_names), Some(UnitTypeId(1)));
        assert_eq!(bound, named);
        assert_eq!(HashSet::from([bound.clone(), named]).len(), 1);
        assert_eq!(serde_json::to_string(&bound).unwrap(), "\"shared\"");
        assert_eq!(
            serde_json::from_str::<UnitKind>("\"shared\"").unwrap(),
            bound
        );

        let removed = units.insert(Unit {
            kind: "before".into(),
            ..Unit::default()
        });
        let second_names = units.bind_types(&second);
        assert_eq!(
            units.get(unit).unwrap().kind.bound_id(&second_names),
            Some(UnitTypeId(0))
        );
        let removed = &units.get(removed).unwrap().kind;
        assert_eq!(removed.as_str(), "before");
        assert!(matches!(removed.0, UnitKindRepr::Named(_)));
        let compiled = CompiledUnits::with_names(&second, second_names);
        assert!(std::ptr::eq(
            compiled.definition_for(&bound).unwrap(),
            &second.units["shared"]
        ));
        assert!(compiled.definition_for(removed).is_none());
    }

    #[test]
    fn custom_unit_ids_keep_key_order_and_owner_replacement_semantics() {
        let mut rules = Ruleset::default();
        for key in ["renamed", "first", "base", "district", "other_leader"] {
            rules.units.insert(key.into(), UnitDef::default());
        }
        let player = Player {
            civilization: "custom_civ".into(),
            leader: "custom_leader".into(),
            ..Player::default()
        };
        let replacement = UniqueContent {
            kind: ContentKind::Unit,
            civilization: Some(player.civilization.clone()),
            leader: Some(player.leader.clone()),
            replaces: Some("base".into()),
            constructible: true,
        };
        rules.unique_content.extend([
            ("renamed".into(), replacement.clone()),
            (
                "first".into(),
                UniqueContent {
                    constructible: false,
                    ..replacement.clone()
                },
            ),
            (
                "district".into(),
                UniqueContent {
                    kind: ContentKind::District,
                    ..replacement.clone()
                },
            ),
            (
                "other_leader".into(),
                UniqueContent {
                    leader: Some("different_leader".into()),
                    ..replacement
                },
            ),
        ]);
        let units = CompiledUnits::new(&rules);
        assert_eq!(units.resolve("unknown"), None);
        for (index, key) in rules.units.keys().enumerate() {
            let id = units.resolve(key).unwrap();
            assert_eq!(id, UnitTypeId(index));
            assert_eq!(units.get(id).unwrap().key, key);
        }
        let compare = |player: &Player, expected: &[&str]| {
            let observed = ConstructionUnitCatalog::new(&units)
                .eligible(player)
                .map(|(key, _)| key)
                .collect::<Vec<_>>();
            assert_eq!(observed, expected);
            let authored = ContentAccess::indexed(&rules, player);
            assert_eq!(
                observed,
                rules
                    .units
                    .keys()
                    .filter(|key| authored.available(ContentKind::Unit, key))
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
            );
        };
        compare(&player, &["district", "renamed"]);
        compare(&Player::default(), &["base", "district"]);
    }
}
