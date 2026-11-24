//! Stock City-State Economic AI savings used for ordinary Gold purchases.

use crate::model::GOLD_Q8_SCALE;
use serde::{Deserialize, Serialize};

const SCALE: i64 = GOLD_Q8_SCALE as i64;
const RATIOS_Q8: [i64; 4] = [85, 113, 28, 28];
const SLUSH: usize = 0;
const UNITS: usize = 1;
const PLOTS: usize = 2;
const GREAT_PEOPLE: usize = 3;
const PLOT_LIMIT_Q8: i64 = 150 * SCALE;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Savings {
    accounts_q8: [i64; 4],
    cached_bank_q8: i64,
}

impl Savings {
    pub(super) fn refresh(&mut self, bank_q8: i64, great_people_available: bool) {
        let delta = bank_q8 - self.cached_bank_q8;
        let mut allocated = 0;
        for (account, ratio) in self.accounts_q8.iter_mut().zip(RATIOS_Q8) {
            let share = (delta * ratio).div_euclid(SCALE);
            *account += share;
            allocated += share;
            if *account < 0 {
                allocated -= *account;
                *account = 0;
            }
        }
        let plots = self.accounts_q8[PLOTS];
        if plots > PLOT_LIMIT_Q8 {
            self.accounts_q8[SLUSH] += plots - PLOT_LIMIT_Q8;
            self.accounts_q8[PLOTS] = PLOT_LIMIT_Q8;
        }
        if !great_people_available {
            self.accounts_q8[SLUSH] += std::mem::take(&mut self.accounts_q8[GREAT_PEOPLE]);
        }
        self.accounts_q8[SLUSH] += delta - allocated;
        if self.accounts_q8[SLUSH] < 0 {
            if bank_q8 <= 0 {
                self.accounts_q8.fill(0);
            } else {
                let mut deficit = -std::mem::take(&mut self.accounts_q8[SLUSH]);
                for account in &mut self.accounts_q8 {
                    let debit = (*account).min(deficit);
                    *account -= debit;
                    deficit -= debit;
                }
            }
        }
        self.cached_bank_q8 = bank_q8;
    }

    fn permits_unit_purchase(&self, price_q8: i64) -> bool {
        let slush = self.accounts_q8[SLUSH];
        let units = self.accounts_q8[UNITS];
        price_q8 >= 0 && slush + units > price_q8 && (units * 2 > price_q8 || slush > price_q8 * 2)
    }

    pub(super) fn permits_builder_purchase(&self, price_q8: i64, threatened: bool) -> bool {
        self.permits_unit_purchase(price_q8)
            || (threatened && price_q8 >= 0 && self.cached_bank_q8 >= price_q8)
    }

    pub(super) fn spend_on_unit(&mut self, price_q8: i64, threatened: bool) {
        debug_assert!(self.permits_builder_purchase(price_q8, threatened));
        let spend_order: &[usize] = if threatened {
            &[SLUSH, UNITS, PLOTS, GREAT_PEOPLE]
        } else {
            &[UNITS, SLUSH]
        };
        let mut remaining = price_q8;
        for &index in spend_order {
            let account = &mut self.accounts_q8[index];
            let debit = (*account).min(remaining);
            *account -= debit;
            remaining -= debit;
        }
        self.cached_bank_q8 -= price_q8;
    }

    pub(super) fn valid(&self) -> bool {
        self.accounts_q8
            .iter()
            .all(|&balance| (0..=i64::from(i32::MAX)).contains(&balance))
            && self.accounts_q8[PLOTS] <= PLOT_LIMIT_Q8
            && i32::try_from(self.cached_bank_q8).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_savings_gate_and_debits_match_the_native_builder_quote() {
        let price = 200 * SCALE;
        let mut savings = Savings::default();
        savings.refresh(257 * SCALE, true);
        assert_eq!(savings.accounts_q8, [22_359, 29_041, 7_196, 7_196]);
        assert!(savings.permits_unit_purchase(price));
        savings.spend_on_unit(price, false);
        assert_eq!(savings.accounts_q8, [200, 0, 7_196, 7_196]);
        assert_eq!(savings.cached_bank_q8, 57 * SCALE);

        let mut exact = Savings::default();
        exact.refresh(256 * SCALE, true);
        assert!(!exact.permits_unit_purchase(price));
        let mut fractional = Savings::default();
        fractional.refresh(256 * SCALE - 1, true);
        assert!(fractional.permits_unit_purchase(price));
    }

    #[test]
    fn threat_allows_actual_gold_and_drains_savings_in_account_order() {
        let price = 200 * SCALE;
        let mut savings = Savings::default();
        savings.refresh(250 * SCALE, true);
        assert!(!savings.permits_builder_purchase(price, false));
        assert!(savings.permits_builder_purchase(price, true));
        savings.spend_on_unit(price, true);
        assert_eq!(savings.accounts_q8, [0, 0, 5_800, 7_000]);
        assert_eq!(savings.cached_bank_q8, 50 * SCALE);

        let mut exact = Savings::default();
        exact.refresh(price, true);
        assert!(exact.permits_builder_purchase(price, true));
        exact.spend_on_unit(price, true);
        assert_eq!(exact.accounts_q8, [0; 4]);
        assert_eq!(exact.cached_bank_q8, 0);

        let mut funded = Savings::default();
        funded.refresh(257 * SCALE, true);
        assert!(funded.permits_builder_purchase(price, false));
        funded.spend_on_unit(price, true);
        assert_eq!(funded.accounts_q8, [0, 200, 7_196, 7_196]);

        let mut unallocated = Savings {
            accounts_q8: [1, 2, 3, 4],
            cached_bank_q8: price,
        };
        unallocated.spend_on_unit(price, true);
        assert_eq!(unallocated.accounts_q8, [0; 4]);
        assert_eq!(unallocated.cached_bank_q8, 0);
    }

    #[test]
    fn signed_savings_changes_floor_shares_and_return_rounding_to_slush() {
        let mut savings = Savings::default();
        savings.refresh(511, true);
        assert_eq!(savings.accounts_q8, [176, 225, 55, 55]);
        savings.refresh(498, true);
        assert_eq!(savings.accounts_q8, [173, 219, 53, 53]);
        savings.refresh(498, false);
        assert_eq!(savings.accounts_q8, [226, 219, 53, 0]);
        savings.refresh(-1, false);
        assert_eq!(savings.accounts_q8, [0; 4]);
        assert_eq!(savings.cached_bank_q8, -1);
    }

    #[test]
    fn plot_savings_are_capped_and_a_positive_bank_deficit_drains_in_account_order() {
        let mut savings = Savings::default();
        savings.refresh(1_500 * SCALE, true);
        assert_eq!(savings.accounts_q8[PLOTS], 150 * SCALE);
        assert_eq!(savings.accounts_q8.iter().sum::<i64>(), 1_500 * SCALE);

        let mut savings = Savings {
            accounts_q8: [0, 1_000, 5_000, 7_000],
            cached_bank_q8: 13_000,
        };
        savings.refresh(9_000, true);
        assert_eq!(savings.accounts_q8, [0, 0, 2_438, 6_562]);
    }
}
