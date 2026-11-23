//! Dense building identities shared by orders, inventories, and compiled construction.
use super::{Ruleset, rule_keys::rule_kind};
use crate::ids::Id;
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

rule_kind!(
    @with_id
    /// A building's ruleset key. Managed games share the installed building key table.
    BuildingKind,
    BuildingTypeId,
    BuildingNames
);

impl BuildingNames {
    pub(crate) fn new(rules: &Ruleset) -> Arc<Self> {
        Self::from_map(&rules.buildings)
    }

    pub(crate) fn matches(&self, rules: &Ruleset) -> bool {
        self.matches_map(&rules.buildings)
    }

    pub(crate) fn kind(self: &Arc<Self>, id: BuildingTypeId) -> BuildingKind {
        BuildingKind(self.bound_key(id))
    }
}

impl BuildingKind {
    pub(crate) fn id_for(&self, names: &Arc<BuildingNames>) -> Option<BuildingTypeId> {
        self.0.id_for(names)
    }

    pub(crate) fn bound_id(&self, names: &Arc<BuildingNames>) -> Option<BuildingTypeId> {
        self.0.bound_id(names)
    }

    pub(crate) fn unbind(&mut self) {
        self.0.unbind();
    }
}
