use crate::{engine::Currency, model::UnitFormation};

const HUNDREDTHS: i128 = 100;
const Q8_ONE: i128 = 256;
const CURRENCY_INCREMENT: i128 = 5;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FavoredYield {
    Production,
    Currency(Currency),
}

#[derive(Clone, Copy)]
pub(crate) struct MercenaryCompanies {
    pub(crate) yield_kind: FavoredYield,
    pub(crate) discount: bool,
}

impl MercenaryCompanies {
    fn modifier(self) -> i128 {
        if self.discount { Q8_ONE / 2 } else { -Q8_ONE }
    }

    fn modify(self, cost: i128) -> i128 {
        cost - (cost * self.modifier()).div_euclid(Q8_ONE)
    }
}

/// Stock city Production before the acquisition yield's own modifiers.
pub(crate) struct ProductionBasis(i128);

impl ProductionBasis {
    pub(crate) fn new(base: i32, speed: u32, formation: UnitFormation, has_facility: bool) -> Self {
        let single = i128::from(base) * i128::from(speed) / (HUNDREDTHS * HUNDREDTHS);
        let full = single * i128::from(formation.size());
        let discount = if formation != UnitFormation::Single && has_facility {
            full / 4
        } else {
            0
        };
        Self(full - discount)
    }

    pub(crate) fn production(self, percent: i32, mercenary: Option<MercenaryCompanies>) -> i32 {
        let mut cost = self.0 * (HUNDREDTHS + i128::from(percent)) / HUNDREDTHS;
        if let Some(mercenary) = mercenary.filter(|m| m.yield_kind == FavoredYield::Production) {
            cost = mercenary.modify(cost);
        }
        to_hundredths(cost)
    }

    pub(crate) fn purchase(
        self,
        currency: Currency,
        percent: i32,
        mercenary: Option<MercenaryCompanies>,
    ) -> i32 {
        let multiplier = match currency {
            Currency::Gold => 4,
            Currency::Faith => 2,
        };
        let mut cost = self.0 * multiplier * i128::from(percent) / HUNDREDTHS;
        if let Some(mercenary) = mercenary {
            cost = match mercenary.yield_kind {
                FavoredYield::Production => cost * Q8_ONE / (Q8_ONE - mercenary.modifier()),
                FavoredYield::Currency(favored) if favored == currency => mercenary.modify(cost),
                FavoredYield::Currency(_) => cost,
            };
        }
        let cost = cost / CURRENCY_INCREMENT * CURRENCY_INCREMENT;
        to_hundredths(cost)
    }
}

fn to_hundredths(cost: i128) -> i32 {
    (cost * HUNDREDTHS).clamp(0, i128::from(i32::MAX)) as i32
}
