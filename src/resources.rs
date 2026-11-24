//! Physical resource connections, revelation credits and static luxury availability.
//! Recurring strategic accumulation remains in `unit_economy`.
use crate::{
    ids::{CityId, PlayerId, PlotId},
    model::{Game, Key, Plot},
    rules::{ResourceClass, ResourceDef, Ruleset},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

mod balances;
mod luxury_amenities;
pub(crate) use crate::rules::compiled_resources::{ResourceTypeId, ResourceTypeNames};
pub(crate) use balances::BalanceKey;
pub use balances::ResourceBalances;
pub use luxury_amenities::LuxuryAmenitiesState;
pub(crate) use luxury_amenities::{
    CityLuxuryAwards, CityLuxuryLoss, initialize_luxury_amenities, note_city_state_luxury_access,
    note_city_state_luxury_change, note_luxury_plot_change, note_luxury_revelation,
    note_resource_owner_change, prepare_city_luxury_loss, reconcile_luxuries_after_city_loss,
    reconcile_luxury_amenities, remove_city_luxury_awards, settle_luxury_amenities,
    settled_luxury_amenities, validate_luxury_amenities,
};

pub(crate) fn resource_revealed(rules: &Ruleset, game: &Game, actor: PlayerId, key: &str) -> bool {
    rules.resources.get(key).is_some_and(|def| {
        def.reveal_technology.as_ref().is_none_or(|tech| {
            game.players
                .get(actor)
                .is_some_and(|player| player.technologies.contains(tech))
        }) || crate::culture::resource_revealed(game, actor, key)
    })
}

pub(crate) fn reveal_technology_resources(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    technology: &str,
) {
    if rules.id != crate::content::STOCK_RULESET_ID {
        return;
    }
    for (key, definition) in &rules.resources {
        if definition.reveal_technology.as_deref() == Some(technology) {
            resolve_resource_revelation(rules, game, actor, key);
        }
    }
}

/// Publish a stock revelation to explored plots and credit each extracting deposit once.
/// Callers invoke this for each first technology completion or free visibility grant.
pub(crate) fn resolve_resource_revelation(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
) {
    if rules.id != crate::content::STOCK_RULESET_ID {
        return;
    }
    let Some(definition) = rules.resources.get(key) else {
        return;
    };
    let Some(player) = game.players.get(actor).filter(|player| player.alive) else {
        return;
    };
    if !resource_revealed(rules, game, actor, key) {
        return;
    }
    let mut deposits = 0_i32;
    let mut memory_updates = Vec::new();
    for &plot in player.discovered.iter() {
        let Some(tile) = game
            .board
            .get(plot)
            .filter(|tile| tile.resource.as_deref() == Some(key))
        else {
            continue;
        };
        if player
            .known_plots
            .get(&plot)
            .is_some_and(|known| known.resource != tile.resource)
        {
            memory_updates.push((plot, tile.resource.clone()));
        }
        if definition.class == ResourceClass::Strategic
            && tile.owner == Some(actor)
            && (extracting_improvement(rules, tile, key, definition)
                || revelation_district(game, actor, plot, tile))
        {
            deposits = deposits.saturating_add(1);
        }
    }
    if deposits == 0 && memory_updates.is_empty() {
        return;
    }
    let player = game.players.get_mut(actor).unwrap();
    for (plot, resource) in memory_updates {
        player.known_plots.get_mut(&plot).unwrap().resource = resource;
    }
    if deposits > 0 {
        let stock = player.resources.entry(key.into()).or_default();
        *stock = stock.saturating_add(deposits);
    }
}

fn revelation_district(game: &Game, actor: PlayerId, plot: PlotId, tile: &Plot) -> bool {
    if let Some(id) = tile.district {
        return game.districts.get(id).is_some_and(|district| {
            district.plot == plot
                && crate::production::district_operational(district)
                && game
                    .cities
                    .get(district.city)
                    .is_some_and(|city| city.owner == actor)
        });
    }
    // City Centers without a separate district record use the city itself.
    if tile.city.is_some_and(|id| {
        game.cities
            .get(id)
            .is_some_and(|city| city.owner == actor && city.plot == plot)
    }) {
        return true;
    }
    // A placed World Wonder already has a complete backing district, even
    // before Production finishes the Wonder itself.
    if let Some(site) = game.world.wonder_sites.get(&plot) {
        return !game.world.pillaged_wonders.contains(&site.kind)
            && game
                .cities
                .get(site.city)
                .is_some_and(|city| city.owner == actor);
    }
    tile.wonder
        .as_deref()
        .and_then(|kind| game.world.operational_wonder(kind))
        .and_then(|id| game.cities.get(id))
        .is_some_and(|city| city.owner == actor)
}

#[derive(Clone, Copy)]
pub(crate) struct DepositConnection<'a> {
    pub key: &'a str,
    pub extracting_improvement: bool,
}

/// City Centers, districts and wonders connect covered deposits on revelation.
/// A partially built district already occupies the tile and reserves the deposit.
fn connected_tile<'p>(rules: &Ruleset, tile: &'p Plot) -> Option<DepositConnection<'p>> {
    let key = tile.resource.as_deref()?;
    let def = rules.resources.get(key)?;
    let covered = tile.city.is_some() || tile.district.is_some() || tile.wonder.is_some();
    if covered {
        return Some(DepositConnection {
            key,
            extracting_improvement: false,
        });
    }
    extracting_improvement(rules, tile, key, def).then_some(DepositConnection {
        key,
        extracting_improvement: true,
    })
}

fn extracting_improvement(rules: &Ruleset, tile: &Plot, key: &str, def: &ResourceDef) -> bool {
    tile.improvement.as_ref().is_some_and(|improvement| {
        if improvement.pillaged {
            return false;
        }
        if def.class == ResourceClass::Luxury
            && matches!(improvement.kind.as_str(), "industry" | "corporation")
        {
            return true;
        }
        let terrain_allowed = rules
            .improvements
            .get(improvement.kind.as_str())
            .is_some_and(|i| {
                i.valid_terrains.is_empty() || i.valid_terrains.contains(&tile.terrain)
            });
        terrain_allowed
            && if key == "oil" && crate::query::is_water(tile) {
                improvement.kind == "offshore_oil_rig"
            } else {
                improvement.kind == def.improvement
                    || rules
                        .improvements
                        .get(improvement.kind.as_str())
                        .is_some_and(|i| i.valid_resources.iter().any(|k| k == key))
            }
    })
}

pub(crate) fn connected_tile_deposit<'p>(rules: &Ruleset, tile: &'p Plot) -> Option<&'p str> {
    connected_tile(rules, tile).map(|deposit| deposit.key)
}

pub(crate) fn connected_deposit<'a>(
    rules: &Ruleset,
    game: &'a Game,
    plot: PlotId,
) -> Option<&'a str> {
    let key = connected_tile_deposit(rules, game.board.get(plot)?)?;
    deposit_accessible(game, plot).then_some(key)
}

fn deposit_accessible(game: &Game, plot: PlotId) -> bool {
    !crate::air::fallout_at(game, plot) && !crate::environment::flood_at(game, plot)
}

/// A valid reservation covers a hidden deposit even before construction finishes.
pub(crate) fn connected_site_deposit<'a>(
    rules: &Ruleset,
    game: &'a Game,
    plot: PlotId,
) -> Option<&'a str> {
    connected_site(rules, game, plot, game.board.get(plot)?).map(|deposit| deposit.key)
}

fn connected_site<'a>(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    tile: &'a Plot,
) -> Option<DepositConnection<'a>> {
    let deposit = connected_tile(rules, tile).or_else(|| {
        let key = tile.resource.as_deref()?;
        let site = game.world.wonder_sites.get(&plot)?;
        let city = game.cities.get(site.city)?;
        (tile.owner == Some(city.owner)
            && resource_revealed(rules, game, city.owner, key)
            && rules
                .resources
                .get(key)
                .is_some_and(|r| r.class == ResourceClass::Strategic))
        .then_some(DepositConnection {
            key,
            extracting_improvement: false,
        })
    })?;
    deposit_accessible(game, plot).then_some(deposit)
}

pub(crate) fn owned_revealed_deposit<'a>(
    rules: &Ruleset,
    game: &'a Game,
    owner: PlayerId,
    plot: PlotId,
    class: ResourceClass,
) -> Option<DepositConnection<'a>> {
    let tile = game
        .board
        .get(plot)
        .filter(|tile| tile.owner == Some(owner))?;
    let deposit = connected_site(rules, game, plot, tile)?;
    (rules.resources[deposit.key].class == class
        && resource_revealed(rules, game, owner, deposit.key))
    .then_some(deposit)
}

/// Distinct connected and revealed resource types physically controlled in a city.
/// Imports, inventory grants and city-state access are not physical city sources;
/// exporting a luxury does not disconnect its underlying local deposit.
pub fn city_connected_resource_types(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    class: ResourceClass,
) -> BTreeSet<Key> {
    let Some(c) = game.cities.get(city) else {
        return BTreeSet::new();
    };
    if !game.players.get(c.owner).is_some_and(|p| p.alive) {
        return BTreeSet::new();
    }
    c.territory
        .iter()
        .filter_map(|&plot| owned_revealed_deposit(rules, game, c.owner, plot, class))
        .map(|deposit| deposit.key.to_owned())
        .collect()
}

/// Connected, revealed luxury deposits physically owned by this actor.
/// Grants, imports and city-state access do not change physical source control.
pub fn connected_luxuries(rules: &Ruleset, game: &Game, actor: PlayerId) -> BTreeMap<Key, i32> {
    let Some(player) = game.players.get(actor).filter(|p| p.alive) else {
        return BTreeMap::new();
    };
    connected_luxury_balances(rules, game, actor, player.resources.names()).into_named()
}

fn connected_luxury_balances(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    names: Option<&Arc<ResourceTypeNames>>,
) -> ResourceBalances {
    let mut result = ResourceBalances::empty_with_names(names);
    for plot in game.board.ids() {
        let Some(tile) = game
            .board
            .get(plot)
            .filter(|tile| tile.owner == Some(actor))
        else {
            continue;
        };
        if let Some(kind) = &tile.resource
            && connected_tile(rules, tile).is_some()
            && deposit_accessible(game, plot)
            && rules.resources[kind.as_str()].class == ResourceClass::Luxury
            && resource_revealed(rules, game, actor, kind)
        {
            let key = names
                .and_then(|names| kind.id_for(names))
                .map_or(BalanceKey::Named(kind), BalanceKey::Installed);
            let amount = result.entry_resolved(key);
            *amount = amount.saturating_add(1);
        }
    }
    result
}

/// Domestic luxury copies are static connections plus explicit grants, never income.
/// Imported and city-state amenities are excluded from this tradable source pool.
pub fn domestic_luxuries(rules: &Ruleset, game: &Game, actor: PlayerId) -> BTreeMap<Key, i32> {
    domestic_luxury_balances(rules, game, actor).into_named()
}

fn domestic_luxury_balances(rules: &Ruleset, game: &Game, actor: PlayerId) -> ResourceBalances {
    let Some(player) = game.players.get(actor).filter(|p| p.alive) else {
        return ResourceBalances::default();
    };
    let mut result = connected_luxury_balances(rules, game, actor, player.resources.names());
    for (key, &amount) in player.resources.iter() {
        if rules
            .resources
            .get(key)
            .is_some_and(|d| d.class == ResourceClass::Luxury)
        {
            add(&mut result, key, amount);
        }
    }
    result
}

/// Identifies ongoing agreements whose domestic sources cannot support their loans.
/// Reciprocal baskets share the accepted offer index as their agreement identity.
pub(crate) fn interrupted_luxury_agreements(rules: &Ruleset, game: &Game) -> BTreeSet<u32> {
    let mut supplies = BTreeMap::new();
    let mut groups: Vec<(u32, Vec<_>)> = Vec::new();
    let mut positions = BTreeMap::new();
    for t in &game.systems.diplomacy.treaties {
        if t.until <= game.turn {
            continue;
        }
        // Treaty baskets are appended on acceptance. Offer IDs instead reflect
        // proposal creation order, which can differ from commitment priority.
        let index = *positions.entry(t.agreement).or_insert_with(|| {
            let index = groups.len();
            groups.push((t.agreement, Vec::new()));
            index
        });
        groups[index].1.push(t);
    }
    let mut cancelled = BTreeSet::new();
    // Reserve complete agreements in acceptance order; a failed reciprocal basket
    // cannot consume supply and spuriously interrupt an unrelated agreement.
    for (agreement, treaties) in groups {
        let mut required: BTreeMap<_, i32> = BTreeMap::new();
        for t in &treaties {
            if t.terms.luxuries.is_empty() {
                continue;
            }
            let supply = supplies
                .entry(t.from)
                .or_insert_with(|| domestic_luxury_balances(rules, game, t.from));
            for (key, n) in &t.terms.luxuries {
                let total = required.entry((t.from, supply.resolve(key))).or_default();
                *total = total.saturating_add(*n);
            }
        }
        if required.is_empty() {
            continue;
        }
        let valid = treaties.iter().all(|t| {
            [t.from, t.to]
                .iter()
                .all(|&id| game.players.get(id).is_some_and(|p| p.alive))
                && !crate::systems::is_at_war(game, t.from, t.to)
        }) && required.iter().all(|((owner, key), n)| {
            supplies[owner].get_resolved(*key).copied().unwrap_or(0) >= *n
        });
        if !valid {
            cancelled.insert(agreement);
            continue;
        }
        for ((owner, key), n) in required {
            *supplies.get_mut(&owner).unwrap().entry_resolved(key) -= n;
        }
    }
    cancelled
}

/// Effective available copies for gameplay and the owner's observation.
/// No reads mutate stock, contracts, or RNG, including after direct fixture edits.
pub fn luxury_availability(rules: &Ruleset, game: &Game, actor: PlayerId) -> BTreeMap<Key, i32> {
    luxury_availability_balances(rules, game, actor).into_named()
}

pub(crate) fn luxury_availability_balances(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> ResourceBalances {
    let (mut owned, imports) = luxury_supply(rules, game, actor);
    owned.retain(|_, amount| *amount > 0);
    for (key, &amount) in imports.iter() {
        add(&mut owned, key, amount);
    }
    owned
}

/// Signed owned copies after existing exports and a separate pool of imports.
pub(crate) fn luxury_supply(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> (ResourceBalances, ResourceBalances) {
    let mut owned = domestic_luxury_balances(rules, game, actor);
    let mut imported = ResourceBalances::empty_with_names(owned.names());
    let account = |treaty: &crate::diplomacy::Treaty| {
        if treaty.from == actor {
            for (key, &amount) in &treaty.terms.luxuries {
                let supply = owned.entry_by_name(key);
                *supply = supply.saturating_sub(amount);
            }
        }
        if treaty.to == actor {
            for (key, &amount) in &treaty.terms.luxuries {
                add(&mut imported, key, amount);
            }
        }
    };
    if rules.id == crate::content::STOCK_RULESET_ID {
        crate::diplomacy::registered_luxury_deals(game).for_each(account);
    } else {
        let cancelled = interrupted_luxury_agreements(rules, game);
        game.systems
            .diplomacy
            .treaties
            .iter()
            .filter(|treaty| treaty.until > game.turn && !cancelled.contains(&treaty.agreement))
            .for_each(account);
    }
    (owned, imported)
}

/// Domestic copies available for a new commitment. Pending proposals reserve
/// nothing; every complete basket is rechecked when the recipient accepts.
pub fn luxury_export_capacity(rules: &Ruleset, game: &Game, actor: PlayerId) -> BTreeMap<Key, i32> {
    let (owned, _) = luxury_supply(rules, game, actor);
    let mut capacity = owned.into_named();
    for quantity in capacity.values_mut() {
        *quantity = (*quantity).max(0);
    }
    capacity
}

pub(crate) fn can_export_luxuries(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    terms: &BTreeMap<Key, i32>,
) -> bool {
    if terms.is_empty() {
        return true;
    }
    let (owned, _) = luxury_supply(rules, game, actor);
    terms.iter().all(|(key, &amount)| {
        amount > 0
            && owned.get(key).copied().unwrap_or(0) >= amount
            && rules
                .resources
                .get(key)
                .is_some_and(|resource| resource.class == ResourceClass::Luxury)
    })
}

fn add(copies: &mut ResourceBalances, key: &str, amount: i32) {
    if amount > 0 {
        let total = copies.entry_by_name(key);
        *total = total.saturating_add(amount);
    }
}
