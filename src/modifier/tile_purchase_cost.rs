use super::{Operation, Value};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TilePurchaseCostRecipient {
    /// An eligible border tile purchase by a city controlled by the policy owner.
    OwnedCityBorderTilePurchase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TilePurchaseCostModifier {
    pub recipient: TilePurchaseCostRecipient,
    pub operation: Operation,
}

impl TilePurchaseCostModifier {
    pub(crate) fn discount(self) -> Option<i32> {
        match (self.recipient, self.operation) {
            (
                TilePurchaseCostRecipient::OwnedCityBorderTilePurchase,
                Operation::AddPercent(Value::TilePurchaseGoldDiscount(percent)),
            ) if (0..=100).contains(&percent) => Some(percent),
            _ => None,
        }
    }
}
