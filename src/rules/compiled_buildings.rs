//! Dense building identities scoped to an installed building catalog.
use super::{BuildingDef, Ruleset};
use crate::{ids::Id, model::Key};
use std::sync::Arc;

/// An ordinal in the installed building catalog's lexical key order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct BuildingTypeId(u32);

impl Id for BuildingTypeId {
    fn from_index(index: usize) -> Self {
        Self(u32::try_from(index).expect("building catalog exceeds ID space"))
    }

    fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Debug)]
pub(crate) struct BuildingNames {
    keys: Box<[Key]>,
}

impl BuildingNames {
    pub(crate) fn new(rules: &Ruleset) -> Arc<Self> {
        Arc::new(Self {
            keys: rules.buildings.keys().cloned().collect(),
        })
    }

    pub(crate) fn matches(&self, rules: &Ruleset) -> bool {
        self.keys.len() == rules.buildings.len() && self.keys.iter().eq(rules.buildings.keys())
    }

    pub(crate) fn resolve(&self, key: &str) -> Option<BuildingTypeId> {
        self.keys
            .binary_search_by(|candidate| candidate.as_str().cmp(key))
            .ok()
            .map(BuildingTypeId::from_index)
    }

    pub(crate) fn key(&self, id: BuildingTypeId) -> &Key {
        &self.keys[id.index()]
    }
}

#[derive(Clone, Copy)]
pub(crate) struct IndexedBuilding<'a, 'r> {
    pub(crate) names: &'a BuildingNames,
    pub(crate) id: BuildingTypeId,
    pub(crate) definition: &'r BuildingDef,
}

impl<'a> IndexedBuilding<'a, '_> {
    pub(crate) fn key(self) -> &'a str {
        self.names.key(self.id)
    }
}
