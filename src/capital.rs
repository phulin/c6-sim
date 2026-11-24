//! Capital claims survive ownership changes. The current seat follows its owner.
use crate::{ids::*, model::*};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

/// The first settlement's location and the city that counts for domination.
/// Dido can change the claim without changing the historical settlement site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapitalIdentity {
    pub first_founded_plot: PlotId,
    pub domination_city: CityId,
}

pub fn domination_city(game: &Game, player: PlayerId) -> Option<CityId> {
    game.players
        .get(player)?
        .capital_identity
        .map(|identity| identity.domination_city)
}

pub fn is_current(game: &Game, city: CityId) -> bool {
    game.cities
        .get(city)
        .and_then(|c| game.players.get(c.owner))
        .is_some_and(|p| p.capital == Some(city))
}

pub fn has_palace(game: &Game, city: CityId) -> bool {
    palace_owner(game, city).is_some()
}

pub fn has_operational_palace(game: &Game, city: CityId) -> bool {
    palace_owner(game, city).is_some_and(|p| !p.palace_pillaged)
}

pub(crate) fn palace_defense_strength(game: &Game, city: CityId) -> i32 {
    3 * i32::from(has_operational_palace(game, city))
}

fn receives_palace(kind: PlayerKind, stock: bool) -> bool {
    kind == PlayerKind::Major || (stock && kind == PlayerKind::CityState)
}

fn palace_owner(game: &Game, city: CityId) -> Option<&Player> {
    game.cities
        .get(city)
        .and_then(|c| game.players.get(c.owner))
        .filter(|p| {
            p.capital == Some(city)
                && receives_palace(p.kind, game.ruleset_id == crate::content::STOCK_RULESET_ID)
        })
}

pub(crate) fn pillage_palace(game: &mut Game, city: CityId) {
    if has_palace(game, city) {
        let owner = game.cities.get(city).unwrap().owner;
        game.players.get_mut(owner).unwrap().palace_pillaged = true;
    }
}

pub fn is_protected(game: &Game, city: CityId) -> bool {
    game.players.iter().any(|(_, p)| {
        p.capital_identity
            .is_some_and(|identity| identity.domination_city == city)
    })
}

fn foreign_major_claims(game: &Game, occupier: PlayerId) -> impl Iterator<Item = CityId> + '_ {
    game.players.iter().filter_map(move |(id, p)| {
        if id == occupier || p.kind != PlayerKind::Major {
            return None;
        }
        p.capital_identity.map(|identity| identity.domination_city)
    })
}

pub(crate) fn has_foreign_major_claim(game: &Game, occupier: PlayerId, city: CityId) -> bool {
    foreign_major_claims(game, occupier).any(|claim| claim == city)
}

pub(crate) fn occupied_foreign_major_claims(game: &Game, occupier: PlayerId) -> i32 {
    foreign_major_claims(game, occupier)
        .filter(|city| game.cities.get(*city).is_some_and(|c| c.owner == occupier))
        .count() as i32
}

pub(crate) fn city_founded(game: &mut Game, actor: PlayerId, city: CityId) {
    let plot = game.cities.get(city).unwrap().plot;
    game.players
        .get_mut(actor)
        .unwrap()
        .capital_identity
        .get_or_insert(CapitalIdentity {
            first_founded_plot: plot,
            domination_city: city,
        });
    city_gained(game, actor, city);
}

/// Call after adding the city to its owner's roster.
pub(crate) fn city_gained(game: &mut Game, actor: PlayerId, city: CityId) {
    let player = game.players.get(actor).unwrap();
    if player.capital.is_none()
        && (game.ruleset_id != crate::content::STOCK_RULESET_ID || player.cities.len() == 1)
    {
        set_seat(game, actor, Some(city));
    }
}

/// Call after removing the city's membership, before removing the city itself.
pub(crate) fn city_lost(game: &mut Game, actor: PlayerId, city: CityId) {
    let p = game.players.get(actor).unwrap();
    if p.capital != Some(city) {
        return;
    }
    let replacement = if game.ruleset_id == crate::content::STOCK_RULESET_ID {
        // The roster is in owner-local slot order. `min_by_key` keeps the first tie.
        p.cities
            .iter()
            .filter_map(|&id| {
                let candidate = game.cities.get(id).unwrap();
                (!candidate.occupied && candidate.population > 0)
                    .then_some((id, candidate.population))
            })
            .min_by_key(|&(_, population)| Reverse(population))
            .map(|(id, _)| id)
    } else {
        p.cities
            .iter()
            .copied()
            .min_by_key(|id| (Reverse(game.cities.get(*id).unwrap().population), *id))
    };
    set_seat(game, actor, replacement);
}

pub(crate) fn move_capital(game: &mut Game, actor: PlayerId, city: CityId) {
    let stock = game.ruleset_id == crate::content::STOCK_RULESET_ID;
    let player = game.players.get_mut(actor).unwrap();
    if stock && player.capital.is_none() {
        return;
    }
    let identity = player
        .capital_identity
        .as_mut()
        .expect("validated capital identity");
    if stock
        || game
            .cities
            .get(identity.domination_city)
            .is_some_and(|c| c.owner == actor)
    {
        identity.domination_city = city;
    }
    set_seat(game, actor, Some(city));
}

fn set_seat(game: &mut Game, actor: PlayerId, next: Option<CityId>) {
    let stock = game.ruleset_id == crate::content::STOCK_RULESET_ID;
    let p = game.players.get_mut(actor).unwrap();
    let previous = std::mem::replace(&mut p.capital, next);
    if previous == next || !receives_palace(p.kind, stock) {
        return;
    }
    p.palace_pillaged = false;
    let Some(previous) = previous else { return };
    let culture = &mut game.systems.culture;
    for (i, work) in culture.works.iter_mut().enumerate() {
        if work.location.city() == Some(previous)
            && work.location.building() == Some("palace")
            && !culture.destroyed_works.contains(&(i as u32))
        {
            if let Some(next) = next {
                if let crate::culture::WorkLocation::Slotted(slot) = &mut work.location {
                    slot.city = next;
                }
            } else {
                culture.destroyed_works.insert(i as u32);
            }
        }
    }
}
