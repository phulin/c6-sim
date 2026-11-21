//! Shared physical resource connections and static luxury availability.
//! Strategic stock accumulation remains in `unit_economy`.
use crate::{
    ids::{CityId, PlayerId, PlotId},
    model::{Game, Key, Plot},
    rules::{ResourceClass, Ruleset},
};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn resource_revealed(rules: &Ruleset, game: &Game, actor: PlayerId, key: &str) -> bool {
    rules.resources.get(key).is_some_and(|def| {
        def.reveal_technology.as_ref().is_none_or(|tech| {
            game.players
                .get(actor)
                .is_some_and(|player| player.technologies.contains(tech))
        }) || crate::culture::resource_revealed(game, actor, key)
    })
}

/// An occupied deposit connects after revelation even if there is no improvement.
/// A partially built district already occupies the tile and reserves the deposit.
pub(crate) fn connected_tile_deposit<'p>(rules: &Ruleset, tile: &'p Plot) -> Option<&'p str> {
    let key = tile.resource.as_deref()?;
    let def = rules.resources.get(key)?;
    let covered = tile.city.is_some() || tile.district.is_some() || tile.wonder.is_some();
    let improved = tile.improvement.as_ref().is_some_and(|improvement| {
        if improvement.pillaged {
            return false;
        }
        if def.class == ResourceClass::Luxury
            && matches!(improvement.kind.as_str(), "industry" | "corporation")
        {
            return true;
        }
        let terrain_allowed = rules.improvements.get(&improvement.kind).is_some_and(|i| {
            i.valid_terrains.is_empty() || i.valid_terrains.contains(&tile.terrain)
        });
        terrain_allowed
            && if key == "oil" && crate::query::is_water(tile) {
                improvement.kind == "offshore_oil_rig"
            } else {
                improvement.kind == def.improvement
                    || rules
                        .improvements
                        .get(&improvement.kind)
                        .is_some_and(|i| i.valid_resources.iter().any(|k| k == key))
            }
    });
    (covered || improved).then_some(key)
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
    let tile = game.board.get(plot)?;
    let key = connected_tile_deposit(rules, tile).or_else(|| {
        let key = tile.resource.as_deref()?;
        let site = game.world.wonder_sites.get(&plot)?;
        let city = game.cities.get(site.city)?;
        (tile.owner == Some(city.owner)
            && resource_revealed(rules, game, city.owner, key)
            && rules
                .resources
                .get(key)
                .is_some_and(|r| r.class == ResourceClass::Strategic))
        .then_some(key)
    })?;
    deposit_accessible(game, plot).then_some(key)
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
        .filter(|plot| {
            game.board
                .get(**plot)
                .is_some_and(|tile| tile.owner == Some(c.owner))
        })
        .filter_map(|plot| connected_site_deposit(rules, game, *plot))
        .filter(|key| {
            rules.resources[*key].class == class && resource_revealed(rules, game, c.owner, key)
        })
        .map(str::to_owned)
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
    for (key, &amount) in &player.resources {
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
    let mut result = domestic_luxuries(rules, game, actor);
    let cancelled = interrupted_luxury_agreements(rules, game);
    // Subtract domestic commitments before adding imports so saturation never
    // hides domestic capacity or accidentally lets an import fund an export.
    for t in &game.systems.diplomacy.treaties {
        if t.until > game.turn && !cancelled.contains(&t.agreement) && t.from == actor {
            for (key, n) in &t.terms.luxuries {
                *result.entry(key.clone()).or_default() -= n;
            }
        }
    }
    for t in &game.systems.diplomacy.treaties {
        if t.until > game.turn && !cancelled.contains(&t.agreement) && t.to == actor {
            for (key, n) in &t.terms.luxuries {
                add(&mut result, key, *n);
            }
        }
    }
    result.retain(|_, n| *n > 0);
    result
}

/// Domestic copies available for a new commitment. Pending proposals reserve
/// nothing; every complete basket is rechecked when the recipient accepts.
pub fn luxury_export_capacity(rules: &Ruleset, game: &Game, actor: PlayerId) -> BTreeMap<Key, i32> {
    let mut result = domestic_luxuries(rules, game, actor);
    let cancelled = interrupted_luxury_agreements(rules, game);
    for t in &game.systems.diplomacy.treaties {
        if t.from == actor && t.until > game.turn && !cancelled.contains(&t.agreement) {
            for (key, n) in &t.terms.luxuries {
                *result.entry(key.clone()).or_default() -= n;
            }
        }
    }
    for n in result.values_mut() {
        *n = (*n).max(0);
    }
    result
}

fn add(copies: &mut BTreeMap<Key, i32>, key: &str, amount: i32) {
    if amount > 0 {
        let total = copies.entry(key.into()).or_default();
        *total = total.saturating_add(amount);
    }
}
