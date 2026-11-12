//! Court of Love: an approximate public-rule profile, never native parity.
use crate::{
    civilization::traits::{self, Trait},
    ids::*,
    model::*,
    rules::Ruleset,
};
use std::collections::BTreeMap;

pub fn has(rules: &Ruleset, game: &Game, player: PlayerId) -> bool {
    game.players.get(player).is_some_and(|p| {
        p.alive && p.kind == PlayerKind::Major && traits::has(rules, p, Trait::CourtLove)
    })
}
/// Authoritative surviving works grouped by current home city. No owner cache:
/// capture, trade, theft and movement take effect through the work's location.
pub(crate) fn work_counts(game: &Game) -> BTreeMap<CityId, i32> {
    let mut counts = BTreeMap::new();
    for (id, work) in game.systems.culture.works.iter().enumerate() {
        if !game.systems.culture.destroyed_works.contains(&(id as u32))
            && let Some(city) = work.location.city()
            && game.cities.contains(city)
        {
            *counts.entry(city).or_default() += 1;
        }
    }
    counts
}
pub(crate) fn penalty(
    rules: &Ruleset,
    game: &Game,
    target: CityId,
    counts: &BTreeMap<CityId, i32>,
) -> i32 {
    let Some(city) = game.cities.get(target) else {
        return 0;
    };
    counts
        .iter()
        .filter_map(|(id, count)| {
            let source = game.cities.get(*id)?;
            (source.owner != city.owner
                && has(rules, game, source.owner)
                && game
                    .board
                    .distance(city.plot, source.plot)
                    .is_some_and(|d| d <= 9))
            .then_some(-*count)
        })
        .sum()
}
/// A unique positive strongest citizen-pressure source must be Eleanor.
/// Ties follow ordinary rebellion in this profile.
pub(crate) fn recipient(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    pressure: &BTreeMap<PlayerId, i64>,
) -> Option<PlayerId> {
    let c = game.cities.get(city)?;
    if !matches!(
        game.players.get(c.owner)?.kind,
        PlayerKind::Major | PlayerKind::CityState
    ) {
        return None;
    }
    let (&winner, &amount) = pressure.iter().max_by_key(|(_, amount)| *amount)?;
    if winner == c.owner
        || amount <= 0
        || pressure.values().filter(|&&n| n == amount).count() != 1
        || !has(rules, game, winner)
    {
        return None;
    }
    Some(winner)
}
