use crate::{
    congress::{Resolution, Side, Target},
    engine::Currency,
    ids::PlayerId,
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
    rules.id == crate::content::STOCK_RULESET_ID
        && unit.acquisition == UnitAcquisition::Trainable
        && super::eligible(unit)
}

pub(crate) fn uses_stock_nihang_basis(rules: &Ruleset, kind: &str, unit: &UnitDef) -> bool {
    rules.id == crate::content::STOCK_RULESET_ID
        && kind == "nihang"
        && unit.acquisition == UnitAcquisition::PurchaseOnly
}

pub(crate) fn research_scaled_unit_production(base: i32, research_progress_percent: i32) -> i32 {
    // The stock cost progression reaches 400% of base at full research progress.
    let percent = HUNDREDTHS + 3 * i128::from(research_progress_percent);
    let whole = i128::from(base) * percent / (HUNDREDTHS * HUNDREDTHS);
    to_hundredths(whole)
}

/// Base and per-construction increase in hundredths. Specialty units have
/// purchase-only catalog definitions, so their Production bases are supplied here.
fn construction_cost(kind: &str, base: i32) -> (i64, i64) {
    let base = i64::from(base);
    match kind {
        "builder" => (base, 400),
        "settler" => (base, 3_000),
        "spy" => (base, 7_500),
        "missionary" | "inquisitor" => (7_500, 600),
        "apostle" => (20_000, 1_500),
        "guru" => (12_000, 1_200),
        "naturalist" | "rock_band" => (30_000, 5_000),
        "warrior_monk" => (10_000, 0),
        _ => (base, 0),
    }
}

fn legacy_construction_count(game: &Game, actor: PlayerId, kind: &str) -> u32 {
    match kind {
        "naturalist" => game.systems.culture.naturalists_purchased.get(&actor),
        "rock_band" => game.systems.culture.rock_bands.purchased.get(&actor),
        "missionary" | "inquisitor" | "apostle" | "guru" => game
            .systems
            .religion
            .purchase_counts
            .get(&actor)
            .and_then(|counts| counts.get(kind)),
        _ => None,
    }
    .copied()
    .unwrap_or(0)
}

fn construction_count(game: &Game, actor: PlayerId, kind: &str) -> u32 {
    game.players
        .get(actor)
        .and_then(|player| {
            player
                .unit_construction_counts
                .get(&game.units.kind_for_key(kind))
        })
        .copied()
        .unwrap_or_else(|| legacy_construction_count(game, actor, kind))
}

pub(crate) fn stock_unit_production(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    kind: &str,
    base: i32,
) -> i64 {
    if kind == "trader" {
        let progress = game.players.get(actor).map_or(0, |player| {
            crate::city_economy::research_progress_percent(rules, player)
        });
        return i64::from(research_scaled_unit_production(base, progress));
    }
    let (base, step) = construction_cost(kind, base);
    if step == 0 {
        base
    } else {
        base + step * i64::from(construction_count(game, actor, kind))
    }
}

pub(crate) fn has_stock_unit_progression(kind: &str) -> bool {
    kind == "trader" || construction_cost(kind, 0).1 > 0
}

pub(crate) fn record_city_unit(rules: &Ruleset, game: &mut Game, actor: PlayerId, kind: &str) {
    if rules.id != crate::content::STOCK_RULESET_ID || construction_cost(kind, 0).1 == 0 {
        return;
    }
    let next = construction_count(game, actor, kind).saturating_add(1);
    let key = game.units.kind_for_key(kind);
    game.players
        .get_mut(actor)
        .expect("city unit requires an owner")
        .unit_construction_counts
        .insert(key, next);
    // A stock snapshot can initially carry its older purchase-only history.
    // Once a type has a construction total, that total owns the history.
    match kind {
        "naturalist" => {
            game.systems.culture.naturalists_purchased.remove(&actor);
        }
        "rock_band" => {
            game.systems.culture.rock_bands.purchased.remove(&actor);
        }
        "missionary" | "inquisitor" | "apostle" | "guru" => {
            let history = &mut game.systems.religion.purchase_counts;
            if let Some(counts) = history.get_mut(&actor) {
                counts.remove(kind);
                if counts.is_empty() {
                    history.remove(&actor);
                }
            }
        }
        _ => {}
    }
}

/// Stock city Production before the acquisition yield's own modifiers.
pub(crate) struct ProductionBasis(i128);

impl ProductionBasis {
    pub(crate) fn new(
        base: impl Into<i128>,
        speed: u32,
        formation: UnitFormation,
        facility_discount_percent: i32,
    ) -> Self {
        // Definitions use hundredths. Game Speed and the facility each round
        // their adjustment in whole Production.
        let single = base.into() * i128::from(speed) / (HUNDREDTHS * HUNDREDTHS);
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

    pub(crate) fn gold_purchase(self, percent: i32, mercenary: Option<MercenaryCompanies>) -> i32 {
        let production = self.purchase_production(mercenary);
        let cost = production * 4 * i128::from(percent) / HUNDREDTHS;
        let cost = apply_purchase_resolution(cost, Currency::Gold, mercenary);
        let cost = cost / CURRENCY_INCREMENT * CURRENCY_INCREMENT;
        to_hundredths(cost)
    }

    pub(crate) fn faith_purchase(
        self,
        discount: i32,
        mercenary: Option<MercenaryCompanies>,
    ) -> i32 {
        let cost = discounted_purchase(self.purchase_production(mercenary) * 2, discount);
        faith_hundredths(apply_purchase_resolution(cost, Currency::Faith, mercenary))
    }

    pub(crate) fn district_faith_purchase(self, discount: i32) -> i32 {
        faith_hundredths(discounted_purchase(self.0 * 2, discount.max(0)))
    }

    fn purchase_production(&self, mercenary: Option<MercenaryCompanies>) -> i128 {
        mercenary
            .filter(|m| m.favored_yield == FavoredYield::Production)
            .map_or(self.0, |m| m.modify(self.0))
    }
}

pub(crate) fn building_faith_purchase(base: i32, speed: u32, discount: i32) -> i32 {
    let whole = i128::from(base) * 2 * i128::from(speed) / (HUNDREDTHS * HUNDREDTHS);
    faith_hundredths(discounted_purchase(whole, discount.max(0)))
}

fn discounted_purchase(cost: i128, discount: i32) -> i128 {
    if discount == 0 {
        cost
    } else {
        (cost * (HUNDREDTHS - i128::from(discount)) / HUNDREDTHS).max(1)
    }
}

fn apply_purchase_resolution(
    cost: i128,
    currency: Currency,
    mercenary: Option<MercenaryCompanies>,
) -> i128 {
    if let Some(mercenary) = mercenary {
        match mercenary.favored_yield {
            // Undo the Production modifier after conversion and purchase modifiers round.
            FavoredYield::Production => cost * Q8_ONE / (Q8_ONE - mercenary.modifier()),
            FavoredYield::Currency(favored) if favored == currency => mercenary.modify(cost),
            FavoredYield::Currency(_) => cost,
        }
    } else {
        cost
    }
}

fn faith_hundredths(cost: i128) -> i32 {
    let increments = (cost / CURRENCY_INCREMENT)
        .clamp(0, i128::from(i32::MAX) / (HUNDREDTHS * CURRENCY_INCREMENT));
    (increments * CURRENCY_INCREMENT * HUNDREDTHS) as i32
}

fn to_hundredths(cost: i128) -> i32 {
    (cost * HUNDREDTHS).clamp(0, i128::from(i32::MAX)) as i32
}
