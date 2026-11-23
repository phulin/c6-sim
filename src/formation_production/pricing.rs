use crate::{
    congress::{Resolution, Side, Target},
    engine::Currency,
    model::{Game, UnitFormation},
    rules::{Ruleset, UnitAcquisition, UnitDef},
};

const HUNDREDTHS: i128 = 100;
const Q8_ONE: i128 = 256;
const CURRENCY_INCREMENT: i128 = 5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FavoredYield {
    Production,
    Currency(Currency),
}

#[derive(Clone, Copy)]
pub(crate) struct MercenaryCompanies {
    favored_yield: FavoredYield,
    side: Side,
}

impl MercenaryCompanies {
    pub(crate) fn active(game: &Game) -> Option<Self> {
        let enactment = game.systems.congress.active.iter().find(|enactment| {
            enactment.resolution == Resolution::MercenaryCompanies && enactment.expires > game.turn
        })?;
        let Target::Currency(yield_key) = &enactment.target else {
            return None;
        };
        let favored_yield = match yield_key.as_str() {
            "production" => FavoredYield::Production,
            "gold" => FavoredYield::Currency(Currency::Gold),
            "faith" => FavoredYield::Currency(Currency::Faith),
            _ => return None,
        };
        Some(Self {
            favored_yield,
            side: enactment.side,
        })
    }

    fn modifier(self) -> i128 {
        match self.side {
            Side::A => -Q8_ONE,
            Side::B => Q8_ONE / 2,
        }
    }

    fn modify(self, cost: i128) -> i128 {
        cost - (cost * self.modifier()).div_euclid(Q8_ONE)
    }
}

pub(crate) fn uses_stock_formations(rules: &Ruleset, unit: &UnitDef) -> bool {
    // Purchase-only units such as the Nihang use their own acquisition prices.
    rules.id == crate::content::STOCK_RULESET_ID
        && unit.acquisition == UnitAcquisition::Trainable
        && super::eligible(unit)
}

/// Stock city Production before the acquisition yield's own modifiers.
pub(crate) struct ProductionBasis(i128);

impl ProductionBasis {
    pub(crate) fn new(
        base: i32,
        speed: u32,
        formation: UnitFormation,
        facility_discount_percent: i32,
    ) -> Self {
        // Definitions use hundredths. Game Speed and the facility each round
        // their adjustment in whole Production.
        let single = i128::from(base) * i128::from(speed) / (HUNDREDTHS * HUNDREDTHS);
        let full = single * i128::from(formation.size());
        let discount = if formation != UnitFormation::Single {
            full * i128::from(facility_discount_percent) / HUNDREDTHS
        } else {
            0
        };
        Self(full - discount)
    }

    pub(crate) fn production(self, percent: i32, mercenary: Option<MercenaryCompanies>) -> i32 {
        let mut cost = self.0 * (HUNDREDTHS + i128::from(percent)) / HUNDREDTHS;
        if let Some(mercenary) = mercenary.filter(|m| m.favored_yield == FavoredYield::Production) {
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
            cost = match mercenary.favored_yield {
                // Favoring Production changes the currency exchange rate.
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
