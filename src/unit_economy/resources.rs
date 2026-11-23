//! Recurring strategic income from connected deposits and active sources.
use crate::{
    ids::PlayerId,
    model::{Game, Key, Player},
    modifier::strategic_resource_policy_income,
    ordinary_content::{self, BuildingEffect, WonderEffect},
    resources::owned_revealed_deposit,
    rules::{ResourceClass, Ruleset},
};
use std::collections::{BTreeMap, BTreeSet};

/// Scale one whole-resource amount from its Standard-speed value.
pub(crate) fn scale_standard_amount(amount: i32, speed_percent: u32) -> i32 {
    let scaled = i64::from(amount) * i64::from(speed_percent) / 100;
    scaled.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// Approximate a one-time charge in whole resources, retaining any positive cost.
pub(crate) fn scale_resource_cost(amount: i32, speed_percent: u32) -> i32 {
    if amount > 0 {
        scale_standard_amount(amount, speed_percent).max(1)
    } else {
        0
    }
}

fn add(income: &mut BTreeMap<Key, i32>, key: &str, amount: i32) {
    if amount > 0 {
        let total = income.entry(key.into()).or_default();
        *total = total.saturating_add(amount);
    }
}

/// Derive income from the actor's city territories. This query uses physical sources
/// and current rules, independent of last-turn power or stock accounting.
pub fn resource_income(rules: &Ruleset, game: &Game, actor: PlayerId) -> BTreeMap<Key, i32> {
    let mut income = BTreeMap::new();
    let Some(player) = game.players.get(actor).filter(|player| player.alive) else {
        return income;
    };
    let government = crate::government::abilities(rules, game, actor)
        .map_or(0, |a| a.strategic_accumulation_per_improved_deposit);
    let accumulation = strategic_resource_policy_income(rules, game, actor);
    let mut seen_deposits = BTreeSet::new();
    for &id in &player.cities {
        let Some(city) = game.cities.get(id).filter(|city| city.owner == actor) else {
            continue;
        };
        let governor = crate::diplomacy::strategic_extraction_bonus(game, id);
        let competition = crate::congress::resource_accumulation_bonus(rules, game, id);
        for &plot in &city.territory {
            let Some(deposit) =
                owned_revealed_deposit(rules, game, actor, plot, ResourceClass::Strategic)
            else {
                continue;
            };
            if !seen_deposits.insert(plot) {
                continue;
            }
            let key = deposit.key;
            let base = if matches!(key, "coal" | "oil" | "uranium") {
                3
            } else {
                2
            };
            let policies = accumulation
                .get(key)
                .map_or(0, |rate| rate.bonus(deposit.extracting_improvement));
            let government = if deposit.extracting_improvement {
                government
            } else {
                0
            };
            let civilization = crate::civilization::complete::resource_accumulation_bonus(
                rules, game, actor, key, plot, base,
            );
            let dedication = crate::environment::resource_extraction_bonus(game, actor, key);
            let amount = i64::from(base)
                + i64::from(government)
                + i64::from(governor)
                + policies
                + i64::from(civilization)
                + i64::from(dedication)
                + i64::from(competition);
            add(
                &mut income,
                key,
                amount.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            );
        }
    }
    // The Bazaar grants one additional unit per distinct local strategic type,
    // not per deposit or for flat income awarded by policies, wonders or people.
    for &city in &player.cities {
        if game.cities.get(city).is_some_and(|c| c.owner == actor) {
            let bonus: i32 = ordinary_content::building_effects(rules, game, city)
                .filter_map(|effect| match effect {
                    BuildingEffect::StrategicAccumulationPerLocalType(amount) => Some(amount),
                    _ => None,
                })
                .sum();
            if bonus > 0 {
                for key in crate::resources::city_connected_resource_types(
                    rules,
                    game,
                    city,
                    ResourceClass::Strategic,
                ) {
                    add(&mut income, &key, bonus);
                }
            }
        }
    }
    // Hattusa checks domestic connected deposits before flat and city-state grants.
    for (key, amount) in crate::diplomacy::citystate_resource_income(rules, game, actor, &income) {
        add(&mut income, &key, amount);
    }
    for (_, _, effect) in ordinary_content::wonder_effects(rules, game, actor) {
        if let WonderEffect::Resource(key, amount) = effect {
            add(&mut income, key, *amount);
        }
    }
    for &city in &player.cities {
        add(
            &mut income,
            "aluminum",
            ordinary_content::spaceport_resource_and_power(rules, game, city) as i32,
        );
    }
    if let Some(grants) = game
        .systems
        .culture
        .people_effects
        .resource_income
        .get(&actor)
    {
        for (key, &amount) in grants {
            if rules
                .resources
                .get(key)
                .is_some_and(|def| def.class == ResourceClass::Strategic)
            {
                add(&mut income, key, amount);
            }
        }
    }
    if crate::environment::golden_dedication(
        game,
        actor,
        crate::environment::Dedication::AutomatonWarfare,
    ) {
        add(&mut income, "uranium", 3);
    }
    income
}

pub(crate) fn collect_resources(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let income = resource_income(rules, game, actor);
    if let Some(player) = game.players.get_mut(actor) {
        for (key, amount) in income {
            let stock = player.resources.entry(key).or_default();
            *stock = stock.saturating_add(amount);
        }
    }
}

/// Apply the owner deactivation cap to available stock, preserving reservations.
pub(crate) fn trim_stockpile(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let cap = ordinary_content::resource_stockpile_capacity(rules, game, actor);
    let mut trimmed = false;
    if let Some(player) = game.players.get_mut(actor) {
        for (key, definition) in &rules.resources {
            if definition.class == ResourceClass::Strategic {
                let excess = player.available_resource(key).saturating_sub(cap);
                if excess > 0 {
                    player.resources.deduct_clamped(key, excess);
                    trimmed = true;
                }
            }
        }
    }
    if trimmed {
        crate::resources::note_resource_owner_change(game, actor);
        crate::resources::reconcile_luxury_amenities(rules, game);
    }
}

/// The owner can offer no more than available stock or a positive configured capacity.
pub(crate) fn strategic_offer_limit(player: &Player, key: &str, cap: i32) -> i32 {
    let available = player.available_resource(key).max(0);
    if cap > 0 {
        available.min(cap)
    } else {
        available
    }
}
