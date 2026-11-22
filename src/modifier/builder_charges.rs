//! Builder charge conditions evaluated once when a new unit is created.
use super::{Operation, RecipientCondition, RecipientKind, Rule, Value};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitAcquisitionSource {
    Production,
    Purchase,
    Grant,
    DistrictGrant,
    AncestralHall,
}

impl UnitAcquisitionSource {
    pub(crate) fn is_trained(self) -> bool {
        matches!(self, Self::Production | Self::Purchase)
    }
}

impl Operation {
    pub(super) fn build_charges(self) -> Option<u32> {
        match self {
            Self::Add(Value::BuildCharges(amount)) => Some(amount),
            _ => None,
        }
    }
}

impl Rule {
    fn builder_acquisition_sources(&self) -> Option<&[UnitAcquisitionSource]> {
        use RecipientCondition::{SameOwner, UnitAcquiredFrom, UnitCanImprove};
        if self.recipient != RecipientKind::AcquiredUnit
            || self.conditions.len() != 3
            || !self.conditions.contains(&SameOwner)
            || !self.conditions.contains(&UnitCanImprove)
        {
            return None;
        }
        self.conditions
            .iter()
            .find_map(|condition| match condition {
                UnitAcquiredFrom(sources) if !sources.is_empty() => Some(sources.as_slice()),
                _ => None,
            })
    }

    pub(crate) fn is_builder_acquisition_rule(&self) -> bool {
        self.builder_acquisition_sources().is_some()
            && !self.operations.is_empty()
            && self
                .operations
                .iter()
                .all(|operation| operation.build_charges().is_some())
    }

    /// The caller supplies a new unit that can improve and belongs to the policy owner.
    pub(crate) fn acquired_builder_charges(
        &self,
        source: UnitAcquisitionSource,
    ) -> impl Iterator<Item = u32> + '_ {
        let applies = self
            .builder_acquisition_sources()
            .is_some_and(|sources| sources.contains(&source));
        self.operations
            .iter()
            .filter(move |_| applies)
            .filter_map(|operation| operation.build_charges())
    }
}
