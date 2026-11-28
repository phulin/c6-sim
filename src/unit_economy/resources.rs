//! Recurring strategic income from connected deposits and active sources.
use crate::{
    ids::{CityId, PlayerId, PlotId},
    model::{Game, Key, Player, PlayerKind},
    modifier::strategic_resource_policy_income,
    ordinary_content::{self, BuildingEffect, WonderEffect},
    resources::{
        BalanceKey, ResourceBalances, ResourceTypeNames, extracting_improvement,
        owned_revealed_deposit, resource_revealed,
    },
    rules::{ResourceClass, Ruleset},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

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

struct ResourceIncome<'a> {
    names: Option<&'a Arc<ResourceTypeNames>>,
    balances: ResourceBalances,
}

impl ResourceIncome<'_> {
    fn add(&mut self, key: BalanceKey<'_>, amount: i32) {
        if amount > 0 {
            // Most players have no income in early turns. Allocate slots on the first
            // positive contribution from an installed resource.
            if matches!(key, BalanceKey::Installed(_)) && self.balances.names().is_none() {
                self.balances.bind(self.names.unwrap());
            }
            let total = self.balances.entry_resolved(key);
            *total = total.saturating_add(amount);
        }
    }

    fn add_named(&mut self, key: &str, amount: i32) {
        if amount > 0 {
            self.add(BalanceKey::from_name(self.names, key), amount);
        }
    }
}

/// Derive income from the actor's city territories. This query uses physical sources
/// and current rules, independent of last-turn power or stock accounting.
pub fn resource_income(rules: &Ruleset, game: &Game, actor: PlayerId) -> BTreeMap<Key, i32> {
    resource_income_balances(rules, game, actor, None).into_named()
}

fn resource_income_balances(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    mut physical_rates_q8: Option<&mut BTreeMap<Key, i64>>,
) -> ResourceBalances {
    let Some(player) = game.players.get(actor).filter(|player| player.alive) else {
        return ResourceBalances::default();
    };
    let names = player.resources.names();
    let mut income = ResourceIncome {
        names,
        balances: ResourceBalances::default(),
    };
    let government = crate::government::abilities(rules, game, actor)
        .map_or(0, |a| a.strategic_accumulation_per_improved_deposit);
    let accumulation = strategic_resource_policy_income(rules, game, actor);
    let mut seen_deposits = BTreeSet::new();
    let mut seen_physical_deposits = BTreeSet::new();
    for &id in &player.cities {
        let Some(city) = game.cities.get(id).filter(|city| city.owner == actor) else {
            continue;
        };
        let governor = crate::diplomacy::strategic_extraction_bonus(game, id);
        let competition = crate::congress::resource_accumulation_bonus(rules, game, id);
        let bazaar_bonus: i32 = ordinary_content::building_effects(rules, game, id)
            .filter_map(|effect| match effect {
                BuildingEffect::StrategicAccumulationPerLocalType(amount) => Some(amount),
                _ => None,
            })
            .sum();
        let mut local_types = BTreeSet::new();
        for &plot in &city.territory {
            let ordinary =
                owned_revealed_deposit(rules, game, actor, plot, ResourceClass::Strategic);
            // The valuation sample uses the purchased plot's extractor. Stock
            // credits continue to use the ordinary connected-deposit rules.
            let physical = physical_rates_q8.as_ref().and_then(|_| {
                purchased_strategic_extraction(rules, game, actor, id, plot)
                    .filter(|_| seen_physical_deposits.insert(plot))
            });
            let Some(key) = ordinary
                .map(|deposit| deposit.key)
                .or(physical.map(|(key, _)| key))
            else {
                continue;
            };
            let deposit_rate = |extracting_improvement| {
                let base = if matches!(key, "coal" | "oil" | "uranium") {
                    3
                } else {
                    2
                };
                let policies = accumulation
                    .get(key)
                    .map_or(0, |rate| rate.bonus(extracting_improvement));
                let government = if extracting_improvement {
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
                amount.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
            };
            let mut collected = None;
            if let Some(deposit) = ordinary {
                let resource = names
                    .and_then(|names| game.board.get(plot)?.resource.as_ref()?.id_for(names))
                    .map_or(BalanceKey::Named(key), BalanceKey::Installed);
                // Bazaar grants track distinct connected types within each city's territory.
                if bazaar_bonus > 0 {
                    local_types.insert(resource);
                }
                if seen_deposits.insert(plot) {
                    let amount = deposit_rate(deposit.extracting_improvement);
                    collected = Some((deposit.extracting_improvement, amount));
                    income.add(resource, amount);
                }
            }
            if let Some((_, improved)) = physical
                && let Some(rates) = physical_rates_q8.as_deref_mut()
            {
                let amount = collected
                    .filter(|&(ordinary_improved, _)| ordinary_improved == improved)
                    .map_or_else(|| deposit_rate(improved), |(_, amount)| amount);
                if amount > 0 {
                    let rate = rates.entry(key.into()).or_default();
                    *rate = rate.saturating_add(i64::from(amount) * 256);
                }
            }
        }
        for resource in local_types {
            income.add(resource, bazaar_bonus);
        }
    }
    // Hattusa checks domestic connected deposits before flat and city-state grants.
    for (key, amount) in crate::diplomacy::citystate_resource_income(rules, game, actor, |key| {
        income.balances.contains_key(key)
    }) {
        income.add_named(&key, amount);
    }
    for (_, _, effect) in ordinary_content::wonder_effects(rules, game, actor) {
        if let WonderEffect::Resource(key, amount) = effect {
            income.add_named(key, *amount);
        }
    }
    for &city in &player.cities {
        income.add_named(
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
        for (key, &amount) in grants.iter() {
            if rules
                .resources
                .get(key)
                .is_some_and(|def| def.class == ResourceClass::Strategic)
            {
                income.add_named(key, amount);
            }
        }
    }
    if crate::environment::golden_dedication(
        game,
        actor,
        crate::environment::Dedication::AutomatonWarfare,
    ) {
        income.add_named("uranium", 3);
    }
    income.balances
}

fn purchased_strategic_extraction<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    city: CityId,
    plot: PlotId,
) -> Option<(&'a str, bool)> {
    let tile = game
        .board
        .get(plot)
        .filter(|tile| tile.owner == Some(actor))?;
    let key = tile.resource.as_deref()?;
    let definition = rules.resources.get(key)?;
    if definition.class != ResourceClass::Strategic || !resource_revealed(rules, game, actor, key) {
        return None;
    }
    let improved = extracting_improvement(rules, tile, key, definition);
    let district_extracts = tile
        .district
        .and_then(|district| game.districts.get(district))
        .is_some_and(|district| district.city == city && !district.pillaged);
    (improved || district_extracts).then_some((key, improved))
}

pub(crate) fn collect_resources(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let mut physical_rates_q8 = (rules.id == crate::content::STOCK_RULESET_ID
        && game
            .players
            .get(actor)
            .is_some_and(|p| p.alive && p.kind == PlayerKind::CityState))
    .then(BTreeMap::new);
    let income = resource_income_balances(rules, game, actor, physical_rates_q8.as_mut());
    if let Some(rates) = physical_rates_q8 {
        game.systems
            .npc
            .city_state_assault_strategics
            .set_accumulation(actor, rates);
    }
    if let Some(player) = game.players.get_mut(actor) {
        player.resources.credit_income(&income);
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
