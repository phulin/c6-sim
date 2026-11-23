//! Shared physical resource connections and static luxury availability.
//! Strategic stock accumulation remains in `unit_economy`.
use crate::{
    ids::{CityId, PlayerId, PlotId},
    model::{Game, Key, Plot},
    rules::{ResourceClass, Ruleset},
};
use std::collections::{BTreeMap, BTreeSet};

mod balances;
mod luxury_amenities;
pub(crate) use crate::rules::compiled_resources::{ResourceTypeId, ResourceTypeNames};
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
    let improved = tile.improvement.as_ref().is_some_and(|improvement| {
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
    });
    improved.then_some(DepositConnection {
        key,
        extracting_improvement: true,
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
    let mut result = BTreeMap::new();
    if !game.players.get(actor).is_some_and(|p| p.alive) {
        return result;
    }
    for plot in game.board.ids() {
        if game
            .board
            .get(plot)
            .is_none_or(|tile| tile.owner != Some(actor))
        {
            continue;
        }
        if let Some(key) = connected_deposit(rules, game, plot)
            && rules.resources[key].class == ResourceClass::Luxury
            && resource_revealed(rules, game, actor, key)
        {
            add(&mut result, key, 1);
        }
    }
    result
}

/// Domestic luxury copies are static connections plus explicit grants, never income.
/// Imported and city-state amenities are excluded from this tradable source pool.
pub fn domestic_luxuries(rules: &Ruleset, game: &Game, actor: PlayerId) -> BTreeMap<Key, i32> {
    let mut result = connected_luxuries(rules, game, actor);
    let Some(player) = game.players.get(actor).filter(|p| p.alive) else {
        return result;
    };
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
    let mut supplies: BTreeMap<PlayerId, BTreeMap<Key, i32>> = BTreeMap::new();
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
        if !treaties.iter().any(|t| !t.terms.luxuries.is_empty()) {
            continue;
        }
        let mut required: BTreeMap<(PlayerId, &str), i32> = BTreeMap::new();
        for t in &treaties {
            for (key, n) in &t.terms.luxuries {
                let total = required.entry((t.from, key)).or_default();
                *total = total.saturating_add(*n);
            }
        }
        for (owner, _) in required.keys() {
            supplies
                .entry(*owner)
                .or_insert_with(|| domestic_luxuries(rules, game, *owner));
        }
        let valid = treaties.iter().all(|t| {
            [t.from, t.to]
                .iter()
                .all(|&id| game.players.get(id).is_some_and(|p| p.alive))
                && !crate::systems::is_at_war(game, t.from, t.to)
        }) && required.iter().all(|((owner, key), n)| {
            supplies
                .get(owner)
                .and_then(|s| s.get(*key))
                .copied()
                .unwrap_or(0)
                >= *n
        });
        if !valid {
            cancelled.insert(agreement);
            continue;
        }
        for ((owner, key), n) in required {
            *supplies
                .entry(owner)
                .or_default()
                .entry(key.into())
                .or_default() -= n;
        }
    }
    cancelled
}

/// Effective available copies for gameplay and the owner's observation.
/// No reads mutate stock, contracts, or RNG, including after direct fixture edits.
pub fn luxury_availability(rules: &Ruleset, game: &Game, actor: PlayerId) -> BTreeMap<Key, i32> {
    let (mut owned, imports) = luxury_supply(rules, game, actor);
    owned.retain(|_, amount| *amount > 0);
    for (key, amount) in imports {
        add(&mut owned, &key, amount);
    }
    owned
}

/// Signed owned copies after existing exports and a separate pool of imports.
pub(crate) fn luxury_supply(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> (BTreeMap<Key, i32>, BTreeMap<Key, i32>) {
    let mut owned = domestic_luxuries(rules, game, actor);
    let mut imported = BTreeMap::new();
    let account = |treaty: &crate::diplomacy::Treaty| {
        if treaty.from == actor {
            for (key, &amount) in &treaty.terms.luxuries {
                let supply = owned.entry(key.clone()).or_default();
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
    let (mut owned, _) = luxury_supply(rules, game, actor);
    for quantity in owned.values_mut() {
        *quantity = (*quantity).max(0);
    }
    owned
}

fn add(copies: &mut BTreeMap<Key, i32>, key: &str, amount: i32) {
    if amount > 0 {
        let total = copies.entry(key.into()).or_default();
        *total = total.saturating_add(amount);
    }
}
