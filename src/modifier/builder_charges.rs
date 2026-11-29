//! Builder charge conditions evaluated once when a new unit is created.
use super::{Operation, Value};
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
