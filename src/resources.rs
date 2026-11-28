//! Physical resource connections, revelation credits and static luxury availability.
//! Recurring strategic accumulation remains in `unit_economy`.

use crate::model::ImprovementKind;
use crate::research::membership::TechnologyId;
use crate::{
    ids::{CityId, PlayerId, PlotId},
    model::{Game, Plot, ResourceKind},
    rules::{ResourceClass, ResourceDef, Ruleset},
};
use std::collections::{BTreeMap, BTreeSet};

mod balances;
mod luxury_amenities;
pub use balances::ResourceBalances;
pub use luxury_amenities::LuxuryAmenitiesState;
pub(crate) use luxury_amenities::{
    CityLuxuryAwards, CityLuxuryLoss, initialize_luxury_amenities, note_city_state_luxury_access,
    note_city_state_luxury_change, note_luxury_plot_change, note_luxury_revelation,
    note_resource_owner_change, prepare_city_luxury_loss, reconcile_luxuries_after_city_loss,
    reconcile_luxury_amenities, remove_city_luxury_awards, settle_luxury_amenities,
    settled_luxury_amenities, validate_luxury_amenities,
};

pub(crate) fn resource_revealed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    key: ResourceKind,
) -> bool {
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
    technology: TechnologyId,
) {
    for (key, definition) in rules.resources.iter() {
        if definition.reveal_technology == Some(technology) {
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
    key: ResourceKind,
) {
    let Some(definition) = rules.resources.get(key) else {
        return;
    };
    let Some(player) = game.players.get(actor).filter(|player| player.alive) else {
        return;
    };
    if !resource_revealed(rules, game, actor, key) {
        return;
    }
    let matching_plots: Vec<_> = player
        .discovered
        .iter()
        .copied()
        .filter(|&plot| {
            game.board
                .get(plot)
                .is_some_and(|tile| tile.resource == Some(key))
        })
        .collect();
    for plot in matching_plots {
        let tile = game.board.get(plot).unwrap();
        let credit = definition.class == ResourceClass::Strategic
            && tile.owner == Some(actor)
            && (extracting_improvement(rules, tile, key, definition)
                || revelation_district(game, actor, plot, tile));
        let player = game.players.get_mut(actor).unwrap();
        if let Some(known) = player.known_plots.get_mut(&plot)
            && known.resource != tile.resource
        {
            known.resource.clone_from(&tile.resource);
        }
        if credit {
            let stock = player.resources.amount_mut(key);
            *stock = stock.saturating_add(1);
        }
        crate::research_boosts::resource_revealed_under_improvement(rules, game, actor, plot, key);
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
        .and_then(|kind| game.world.operational_wonder(kind))
        .and_then(|id| game.cities.get(id))
        .is_some_and(|city| city.owner == actor)
}

#[derive(Clone, Copy)]
pub(crate) struct DepositConnection {
    pub key: ResourceKind,
    pub extracting_improvement: bool,
}

/// City Centers, districts and wonders connect covered deposits on revelation.
/// A partially built district already occupies the tile and reserves the deposit.
fn connected_tile(rules: &Ruleset, tile: &Plot) -> Option<DepositConnection> {
    let key = tile.resource?;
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

pub(crate) fn extracting_improvement(
    rules: &Ruleset,
    tile: &Plot,
    key: ResourceKind,
    def: &ResourceDef,
) -> bool {
    tile.improvement.as_ref().is_some_and(|improvement| {
        if improvement.pillaged {
            return false;
        }
        if def.class == ResourceClass::Luxury
            && matches!(
                improvement.kind,
                ImprovementKind::Industry | ImprovementKind::Corporation
            )
        {
            return true;
        }
        let terrain_allowed = rules.improvements.get(improvement.kind).is_some_and(|i| {
            i.valid_terrains.is_empty() || i.valid_terrains.contains(&tile.terrain)
        });
        terrain_allowed
            && if key == ResourceKind::Oil && crate::query::is_water(tile) {
                improvement.kind == ImprovementKind::OffshoreOilRig
            } else {
                Some(improvement.kind) == def.improvement
                    || rules
                        .improvements
                        .get(improvement.kind)
                        .is_some_and(|i| i.valid_resources.contains(&key))
            }
    })
}

pub(crate) fn connected_tile_deposit(rules: &Ruleset, tile: &Plot) -> Option<ResourceKind> {
    connected_tile(rules, tile).map(|deposit| deposit.key)
}

pub(crate) fn connected_deposit(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
) -> Option<ResourceKind> {
    let key = connected_tile_deposit(rules, game.board.get(plot)?)?;
    deposit_accessible(game, plot).then_some(key)
}

fn deposit_accessible(game: &Game, plot: PlotId) -> bool {
    !crate::air::fallout_at(game, plot) && !crate::environment::flood_at(game, plot)
}

/// A valid reservation covers a hidden deposit even before construction finishes.
pub(crate) fn connected_site_deposit(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
) -> Option<ResourceKind> {
    connected_site(rules, game, plot, game.board.get(plot)?).map(|deposit| deposit.key)
}

fn connected_site(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    tile: &Plot,
) -> Option<DepositConnection> {
    let deposit = connected_tile(rules, tile).or_else(|| {
        let key = tile.resource?;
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

pub(crate) fn owned_revealed_deposit(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    plot: PlotId,
    class: ResourceClass,
) -> Option<DepositConnection> {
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
) -> BTreeSet<ResourceKind> {
    let Some(c) = game.cities.get(city) else {
        return BTreeSet::new();
    };
    if !game.players.get(c.owner).is_some_and(|p| p.alive) {
        return BTreeSet::new();
    }
    c.territory
        .iter()
        .filter_map(|&plot| owned_revealed_deposit(rules, game, c.owner, plot, class))
        .map(|deposit| deposit.key)
        .collect()
}

/// Connected, revealed luxury deposits physically owned by this actor.
/// Grants, imports and city-state access do not change physical source control.
pub fn connected_luxuries(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> BTreeMap<ResourceKind, i32> {
    if !game.players.get(actor).is_some_and(|player| player.alive) {
        return BTreeMap::new();
    }
    connected_luxury_balances(rules, game, actor)
        .iter()
        .map(|(kind, &amount)| (kind, amount))
        .collect()
}

fn connected_luxury_balances(rules: &Ruleset, game: &Game, actor: PlayerId) -> ResourceBalances {
    let mut result = ResourceBalances::default();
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
            && rules.resources[*kind].class == ResourceClass::Luxury
            && resource_revealed(rules, game, actor, *kind)
        {
            add(&mut result, *kind, 1);
        }
    }
    result
}

/// Domestic luxury copies are static connections plus explicit grants, never income.
/// Imported and city-state amenities are excluded from this tradable source pool.
pub fn domestic_luxuries(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> BTreeMap<ResourceKind, i32> {
    domestic_luxury_balances(rules, game, actor)
        .iter()
        .map(|(kind, &amount)| (kind, amount))
        .collect()
}

fn domestic_luxury_balances(rules: &Ruleset, game: &Game, actor: PlayerId) -> ResourceBalances {
    let Some(player) = game.players.get(actor).filter(|p| p.alive) else {
        return ResourceBalances::default();
    };
    let mut result = connected_luxury_balances(rules, game, actor);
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

/// Effective available copies for gameplay and the owner's observation.
/// No reads mutate stock, contracts, or RNG, including after direct fixture edits.
pub fn luxury_availability(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> BTreeMap<ResourceKind, i32> {
    luxury_availability_balances(rules, game, actor)
        .iter()
        .map(|(kind, &amount)| (kind, amount))
        .collect()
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
    let mut imported = ResourceBalances::default();
    let account = |treaty: &crate::diplomacy::Treaty| {
        if treaty.from == actor {
            for (&key, &amount) in &treaty.terms.luxuries {
                let supply = owned.amount_mut(key);
                *supply = supply.saturating_sub(amount);
            }
        }
        if treaty.to == actor {
            for (&key, &amount) in &treaty.terms.luxuries {
                add(&mut imported, key, amount);
            }
        }
    };
    {
        crate::diplomacy::registered_luxury_deals(game).for_each(account);
    }
    (owned, imported)
}

/// Domestic copies available for a new commitment. Pending proposals reserve
/// nothing; every complete basket is rechecked when the recipient accepts.
pub fn luxury_export_capacity(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> BTreeMap<ResourceKind, i32> {
    let (owned, _) = luxury_supply(rules, game, actor);
    owned
        .iter()
        .map(|(kind, &amount)| (kind, amount.max(0)))
        .collect()
}

pub(crate) fn can_export_luxuries(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    terms: &BTreeMap<ResourceKind, i32>,
) -> bool {
    if terms.is_empty() {
        return true;
    }
    let (owned, _) = luxury_supply(rules, game, actor);
    terms.iter().all(|(&key, &amount)| {
        amount > 0
            && owned.get(key).copied().unwrap_or(0) >= amount
            && rules
                .resources
                .get(key)
                .is_some_and(|resource| resource.class == ResourceClass::Luxury)
    })
}

fn add(copies: &mut ResourceBalances, key: ResourceKind, amount: i32) {
    if amount > 0 {
        let total = copies.amount_mut(key);
        *total = total.saturating_add(amount);
    }
}
