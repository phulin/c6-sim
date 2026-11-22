//! Dense unit identities scoped to one installed ruleset.
use super::{Ruleset, UnitDef};
use crate::{
    civilization::{self, ContentKind, UniqueContent},
    model::Player,
    unit_economy,
};
use std::cell::OnceCell;

/// An ordinal in the installed unit catalog's lexical key order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct UnitTypeId(usize);

pub(crate) struct CompiledUnits<'r> {
    entries: Vec<UnitType<'r>>,
}

pub(crate) struct UnitType<'r> {
    pub(crate) key: &'r str,
    pub(crate) definition: &'r UnitDef,
    unique: Option<&'r UniqueContent>,
    replacements: Vec<(Option<UnitTypeId>, &'r UniqueContent)>,
}

impl<'r> CompiledUnits<'r> {
    pub(crate) fn new(rules: &'r Ruleset) -> Self {
        let mut units = Self {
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
        self.entries
            .binary_search_by_key(&key, |unit| unit.key)
            .ok()
            .map(UnitTypeId)
    }

    pub(crate) fn get(&self, id: UnitTypeId) -> Option<&UnitType<'r>> {
        self.entries.get(id.0)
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
    use crate::civilization::ContentAccess;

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
