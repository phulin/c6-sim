use super::{Operation, Value};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpgradeCostRecipient {
    /// An eligible field upgrade of a unit controlled by the policy owner.
    OwnedUnitUpgrade,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpgradeCostChannel {
    Gold,
    StrategicResource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpgradeCostModifier {
    pub recipient: UpgradeCostRecipient,
    pub operation: Operation,
}

impl UpgradeCostModifier {
    pub(crate) fn discount(self) -> Option<(UpgradeCostChannel, i32)> {
        match (self.recipient, self.operation) {
            (
                UpgradeCostRecipient::OwnedUnitUpgrade,
                Operation::AddPercent(Value::UpgradeCostDiscount { channel, percent }),
            ) if (0..=100).contains(&percent) => Some((channel, percent)),
            _ => None,
        }
    }
}
