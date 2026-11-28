use super::NpcPolicy;
use crate::model::UnitKind;
use crate::{
    engine::Command, model::Production, player_view::PlayerView, standard_rules::definition_order,
};
use std::cmp::Reverse;

const Q8: i128 = 256;

pub(super) fn opening_order(policy: &NpcPolicy, view: &PlayerView<'_>) -> Option<Command> {
    let forecast = view.npc_opening_production_choices()?;
    let activation = &policy.activation;
    let current = activation.current == Some((view.turn(), view.player()));
    if (current && activation.count >= activation.budget) || !view.obligations().is_empty() {
        return None;
    }

    let rate = opening_rate(forecast.tile_production_q8, forecast.happiness_percent);
    let mut best = None;
    for (command, cost) in forecast.choices {
        if current && (!activation.unused(&command) || !activation.can_attempt_production(&command))
        {
            continue;
        }
        let Command::SetProduction { production, .. } = &command else {
            continue;
        };
        let delay = opening_delay(cost, rate)?;
        let priority = opening_priority(production)?;
        let unit_value_q8 = opening_unit_rating(production, forecast.known_warriors);
        let score = opening_score(production, delay, forecast.speed_percent, unit_value_q8)?;
        let key = (score, Reverse(priority));
        if score > 0 && best.as_ref().is_none_or(|(current, _)| key > *current) {
            best = Some((key, command));
        }
    }
    best.map(|(_, command)| command)
}

pub(crate) fn opening_unit_rating(item: &Production, known_warriors: u32) -> u32 {
    use crate::npc::opening_combat::{WARRIOR_PROFIT_Q8, slinger_profit_q8};

    match item {
        Production::Unit(order) if order.kind == UnitKind::Slinger => {
            slinger_profit_q8(known_warriors)
        }
        _ => WARRIOR_PROFIT_Q8,
    }
}

pub(crate) fn opening_score(
    item: &Production,
    delay: u32,
    speed_percent: u32,
    unit_value_q8: u32,
) -> Option<i64> {
    match item {
        Production::Building(kind) if *kind == crate::model::BuildingKind::Monument => {
            opening_monument_value(delay, speed_percent)
        }
        Production::Unit(order) => match order.kind {
            UnitKind::Scout => Some(0),
            UnitKind::Warrior | UnitKind::Slinger => {
                Some(opening_value(delay, unit_value_q8, speed_percent))
            }
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn opening_rate(tile_production_q8: i64, happiness_percent: i32) -> i64 {
    // The opening forecast applies the amenities delta to tile work.
    tile_production_q8 + tile_production_q8 * i64::from(happiness_percent) / 100
}

pub(crate) fn opening_delay(cost: i32, rate_q8: i64) -> Option<u32> {
    if cost < 0 || rate_q8 <= 0 {
        return None;
    }
    let cost = i128::from(cost) * Q8;
    let rate = i128::from(rate_q8) * 100;
    u32::try_from((cost + rate - 1) / rate).ok()
}

pub(crate) fn opening_discount(turns: u32, amount_q8: u32, speed_percent: u32) -> i64 {
    discount_income_stream(i64::from(turns), i64::from(amount_q8), speed_percent)
}

pub(crate) fn discount_income_stream(turns: i64, amount_q8: i64, speed_percent: u32) -> i64 {
    if turns < 0 {
        return 0;
    }
    if turns == 0 {
        return amount_q8;
    }
    let turns = i128::from(turns);
    let scale = 100 * Q8;
    let discount_rate = 2 * scale / i128::from(speed_percent);
    let linear = turns * discount_rate / 100;
    let quadratic = (linear * discount_rate / scale) * (turns - 1);
    let cubic = (quadratic * discount_rate / scale) * (turns - 2);
    let sum = linear + quadratic / 2 + cubic * 42 / Q8;
    let divisor = ((sum + Q8) * discount_rate / scale).max(2);
    (((i128::from(amount_q8) * sum) >> 8) * Q8 / divisor) as i64
}

pub(crate) fn opening_value(delay: u32, amount_q8: u32, speed_percent: u32) -> i64 {
    let horizon = speed_percent;
    opening_discount(horizon, amount_q8, speed_percent)
        - opening_discount(delay, amount_q8, speed_percent)
}

fn opening_monument_value(delay: u32, speed_percent: u32) -> Option<i64> {
    speed_percent.checked_sub(delay)?;
    let value = opening_value(delay, Q8 as u32, speed_percent);
    let culture = value / Q8 as i64 * Q8 as i64;
    Some(value + culture)
}

fn opening_priority(item: &Production) -> Option<(u8, usize)> {
    match item {
        Production::Building(_) => Some((0, 0)),
        Production::Unit(order) => {
            let index = definition_order::UNITS
                .iter()
                .position(|&key| key == order.kind)
                .unwrap_or(definition_order::UNITS.len());
            Some((1, index))
        }
        Production::Project(_) => Some((2, 0)),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
