use crate::{model::ResourceKind, rules::stock_kinds::KindMap};
use serde::{Deserialize, Serialize};
use std::ops::{Deref, DerefMut};

/// Stock and reserved quantities, serialized by stock resource key.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ResourceBalances(KindMap<ResourceKind, i32>);

impl Deref for ResourceBalances {
    type Target = KindMap<ResourceKind, i32>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for ResourceBalances {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl PartialEq for ResourceBalances {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl Eq for ResourceBalances {}

impl FromIterator<(ResourceKind, i32)> for ResourceBalances {
    fn from_iter<T: IntoIterator<Item = (ResourceKind, i32)>>(entries: T) -> Self {
        Self(entries.into_iter().collect())
    }
}

impl<const N: usize> From<[(ResourceKind, i32); N]> for ResourceBalances {
    fn from(entries: [(ResourceKind, i32); N]) -> Self {
        Self(entries.into())
    }
}

impl ResourceBalances {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn amount_mut(&mut self, kind: ResourceKind) -> &mut i32 {
        self.get_or_insert_with(kind, i32::default)
    }

    pub(crate) fn credit_income(&mut self, income: &Self) {
        for (kind, &amount) in income.iter() {
            let balance = self.amount_mut(kind);
            *balance = balance.saturating_add(amount);
        }
    }

    pub(crate) fn deduct_clamped(&mut self, kind: ResourceKind, amount: i32) {
        debug_assert!(amount >= 0);
        if let Some(balance) = self.get_mut(kind) {
            *balance = balance.saturating_sub(amount).max(0);
        }
    }

    /// Pay from stock after reservations, up to demand, without creating a missing balance.
    pub(crate) fn spend_available_up_to(
        &mut self,
        reserved: &Self,
        kind: ResourceKind,
        demand: i64,
    ) -> i32 {
        debug_assert!(demand >= 0);
        let available = self
            .get(kind)
            .copied()
            .unwrap_or(0)
            .saturating_sub(reserved.get(kind).copied().unwrap_or(0))
            .max(0);
        let paid = i64::from(available).min(demand) as i32;
        self.deduct_clamped(kind, paid);
        paid
    }
}

impl Extend<(ResourceKind, i32)> for ResourceBalances {
    fn extend<T: IntoIterator<Item = (ResourceKind, i32)>>(&mut self, entries: T) {
        for (kind, amount) in entries {
            self.insert(kind, amount);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ResourceKind::{Amber, Coal, Iron, Turtles};

    #[test]
    fn resource_balances_preserve_lexical_stock_keys() {
        let wire = r#"{"amber":0,"coal":-17,"iron":3,"turtles":1}"#;
        let mut balances: ResourceBalances = serde_json::from_str(wire).unwrap();
        assert_eq!(balances.get(Iron), Some(&3));
        assert_eq!(balances.get(Amber), Some(&0));
        assert_eq!(balances.get(ResourceKind::Silk), None);
        assert_eq!(serde_json::to_string(&balances).unwrap(), wire);

        assert_eq!(balances.remove(Amber), Some(0));
        *balances.amount_mut(Amber) += 4;
        assert_eq!(balances.insert(Coal, 5), Some(-17));
        balances.retain(|kind, _| kind != Iron);
        assert_eq!(
            serde_json::to_string(&balances).unwrap(),
            r#"{"amber":4,"coal":5,"turtles":1}"#
        );
        balances.retain(|_, _| false);
        assert!(balances.is_empty());
        assert_eq!(balances, ResourceBalances::default());
        assert_eq!(serde_json::to_string(&balances).unwrap(), "{}");
    }

    #[test]
    fn income_credit_preserves_keys_and_saturates() {
        let mut stock = ResourceBalances::from([(Iron, i32::MAX - 1)]);
        let income = ResourceBalances::from([(Coal, 3), (Iron, 2), (Turtles, 5)]);
        stock.credit_income(&income);
        assert_eq!(stock.get(Amber), None);
        assert_eq!(stock.get(Coal), Some(&3));
        assert_eq!(stock.get(Iron), Some(&i32::MAX));
        assert_eq!(stock.get(Turtles), Some(&5));

        stock.credit_income(&income);
        assert_eq!(stock.get(Coal), Some(&6));
        assert_eq!(stock.get(Iron), Some(&i32::MAX));
        assert_eq!(stock.get(Turtles), Some(&10));
    }
}
