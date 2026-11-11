//! Recurring strategic income from connected deposits and active sources.
use crate::{
    ids::PlayerId,
    model::{Game, Key, Plot},
    ordinary_content::{self, PolicyEffect, WonderEffect},
    rules::{ResourceClass, Ruleset},
};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn resource_revealed(rules: &Ruleset, game: &Game, actor: PlayerId, key: &str) -> bool {
    rules.resources.get(key).is_some_and(|def| {
        def.class == ResourceClass::Strategic
            && (def.reveal_technology.as_ref().is_none_or(|tech| {
                game.players
                    .get(actor)
                    .is_some_and(|player| player.technologies.contains(tech))
            }) || crate::culture::resource_revealed(game, actor, key))
    })
}

/// An occupied deposit connects after revelation even if there is no improvement.
/// A partially built district already occupies the tile and reserves the deposit.
pub(crate) fn connected_deposit<'p>(rules: &Ruleset, tile: &'p Plot) -> Option<&'p str> {
    let key = tile.resource.as_deref()?;
    let def = rules.resources.get(key)?;
    if def.class != ResourceClass::Strategic || tile.pillaged {
        return None;
    }
    let covered = tile.city.is_some() || tile.district.is_some() || tile.wonder.is_some();
    let improved = tile.improvement.as_ref().is_some_and(|improvement| {
        !improvement.pillaged
            && if key == "oil" && crate::query::is_water(tile) {
                improvement.kind == "offshore_oil_rig"
            } else {
                improvement.kind == def.improvement
            }
    });
    (covered || improved).then_some(key)
}

fn add(income: &mut BTreeMap<Key, i32>, key: &str, amount: i32) {
    if amount > 0 {
        let total = income.entry(key.into()).or_default();
        *total = total.saturating_add(amount);
    }
}

/// Read the actor's city territories once. This query uses physical sources
/// and current rules, independent of last-turn power or stock accounting.
pub fn resource_income(rules: &Ruleset, game: &Game, actor: PlayerId) -> BTreeMap<Key, i32> {
    let mut income = BTreeMap::new();
    let Some(player) = game.players.get(actor).filter(|player| player.alive) else {
        return income;
    };
    let accumulation: Vec<_> = ordinary_content::active_policy_effects(rules, game, actor)
        .filter_map(|effect| match effect {
            PolicyEffect::ResourceAccumulation(keys, amount) => Some((keys, amount)),
            _ => None,
        })
        .collect();
    let mut seen_deposits = BTreeSet::new();
    for &id in &player.cities {
        let Some(city) = game.cities.get(id).filter(|city| city.owner == actor) else {
            continue;
        };
        let governor = crate::diplomacy::strategic_extraction_bonus(game, id);
        let competition = crate::congress::resource_accumulation_bonus(rules, game, id);
        for &plot in &city.territory {
            let Some(tile) = game
                .board
                .get(plot)
                .filter(|tile| tile.owner == Some(actor))
            else {
                continue;
            };
            let Some(key) = connected_deposit(rules, tile) else {
                continue;
            };
            if !resource_revealed(rules, game, actor, key) || !seen_deposits.insert(plot) {
                continue;
            }
            let base = if matches!(key, "coal" | "oil" | "uranium") {
                3
            } else {
                2
            };
            let policies = accumulation
                .iter()
                .filter(|(keys, _)| keys.iter().any(|candidate| candidate == key))
                .map(|(_, amount)| *amount)
                .sum::<i32>();
            let amount = base
                + governor
                + policies
                + crate::civilization::complete::resource_accumulation_bonus(
                    rules, game, actor, key, plot, base,
                )
                + crate::environment::resource_extraction_bonus(game, actor, key);
            let amount = amount.saturating_add(competition);
            add(&mut income, key, amount);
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

pub(super) fn collect_resources(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let income = resource_income(rules, game, actor);
    let cap = ordinary_content::resource_stockpile_capacity(rules, game, actor);
    if let Some(player) = game.players.get_mut(actor) {
        for (key, amount) in income {
            let stock = player.resources.entry(key).or_default();
            // Above-cap stock can arise from existing one-off grants or capacity loss.
            // Stop new gains until the balance falls below the current cap.
            if *stock < cap {
                *stock = stock.saturating_add(amount).min(cap);
            }
        }
    }
}
