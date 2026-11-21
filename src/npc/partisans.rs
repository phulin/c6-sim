//! Approximate rebel waves from sustained city Amenity shortages.

use crate::{
    city_economy::HappinessLevel,
    ids::PlayerId,
    model::{Era, Game, PlayerKind},
    query,
    rules::{Domain, Ruleset, UnitClass},
};
use std::collections::BTreeSet;

pub(crate) fn partisan_kind(rules: &Ruleset, era: Era) -> Option<&str> {
    rules
        .units
        .iter()
        .filter(|(key, def)| {
            def.domain == Domain::Land
                && def.class == UnitClass::AntiCavalry
                && def.era <= era
                && !rules.unique_content.contains_key(*key)
        })
        .max_by_key(|(_, def)| (def.era, def.melee))
        .map(|(key, _)| key.as_str())
}

pub(super) fn advance_amenity_rebels(
    rules: &Ruleset,
    game: &mut Game,
    barbarian: PlayerId,
    events: &mut Vec<String>,
) {
    let speed = crate::environment::speed_percent(game);
    let mut due = Vec::new();
    let cities: Vec<_> = game.cities.ids().collect();
    for city in cities {
        let owner = game.cities.get(city).unwrap().owner;
        let wave = game
            .players
            .get(owner)
            .filter(|p| p.alive && p.kind == PlayerKind::Major)
            .and_then(|_| match query::happiness(rules, game, city) {
                HappinessLevel::Unrest => Some((8_u32, 1)),
                HappinessLevel::Revolt => Some((4, 2)),
                _ => None,
            });
        let rounds = &mut game.cities.get_mut(city).unwrap().amenity_rebel_rounds;
        if let Some((base_interval, count)) = wave {
            *rounds = rounds.saturating_add(1);
            let interval = base_interval.saturating_mul(speed).div_ceil(100);
            if *rounds >= interval {
                due.push((city, count));
            }
        } else {
            *rounds = 0;
        }
    }
    if due.is_empty() {
        return;
    }
    let Some(kind) = partisan_kind(rules, game.world.era) else {
        return;
    };
    let mut occupied: BTreeSet<_> = game.units.iter().map(|(_, unit)| unit.plot).collect();
    for (city, count) in due {
        let state = game.cities.get(city).unwrap();
        let mut slots: Vec<_> = state
            .territory
            .iter()
            .copied()
            .filter_map(|plot| {
                let distance = game.board.distance(state.plot, plot)?;
                let tile = game.board.get(plot)?;
                (distance > 0
                    && distance <= 3
                    && tile.owner == Some(state.owner)
                    && tile.city.is_none()
                    && query::is_passable_land(tile)
                    && crate::geography::natural_wonder_at(game, plot).is_none()
                    && !occupied.contains(&plot))
                .then_some((distance, plot))
            })
            .collect();
        slots.sort_unstable();
        let spawned = slots.len().min(count);
        if spawned == 0 {
            continue;
        }
        for (_, plot) in slots.into_iter().take(spawned) {
            crate::engine::create_unit(rules, game, barbarian, kind, plot);
            occupied.insert(plot);
        }
        game.cities.get_mut(city).unwrap().amenity_rebel_rounds = 0;
        events.push(format!(
            "Rebel partisans appeared near City {} ({spawned})",
            city.0
        ));
    }
}
