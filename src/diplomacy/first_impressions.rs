use crate::{
    ids::PlayerId,
    model::{Game, Player, PlayerKind},
    rng::Rng,
    setup::GameDifficulty,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const NATIVE_SEATS: u8 = 64;
const BARBARIAN_SEAT: u8 = NATIVE_SEATS - 1;
const FREE_CITIES_SEAT: u8 = BARBARIAN_SEAT - 1;
const DECAY_ACTIVATIONS: u8 = 10;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FirstImpressions {
    seats: BTreeMap<u8, Seat>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    active: BTreeMap<PlayerId, BTreeMap<PlayerId, Impression>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Seat {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    player: Option<PlayerId>,
    rolls: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Impression {
    modifier: i8,
    activations: u8,
}

fn roll_targets(rng: &mut Rng) -> Vec<u8> {
    let mut rolls = vec![0; usize::from(NATIVE_SEATS)];
    // The second initialization pass starts at target seat zero again.
    for _ in 0..2 {
        for roll in &mut rolls {
            *roll = rng.below(100).unwrap() as u8;
        }
    }
    rolls
}

pub(crate) fn initialize(game: &mut Game) {
    let ordinary = game.players.iter().filter_map(|(id, player)| {
        matches!(player.kind, PlayerKind::Major | PlayerKind::CityState).then_some(id)
    });
    let free_cities = crate::lifecycle::free_cities_recipient(game).map(|(id, _)| id);
    let barbarian = game
        .players
        .iter()
        .find_map(|(id, player)| (player.kind == PlayerKind::Barbarian).then_some(id));
    // Simulator setups can seat up to 64 ordinary players. The native rolls
    // cover the first 62, alongside both reserved factions.
    let seats = (0..FREE_CITIES_SEAT)
        .zip(ordinary.map(Some))
        .chain([(FREE_CITIES_SEAT, free_cities), (BARBARIAN_SEAT, barbarian)])
        .map(|(native, player)| {
            let rolls = roll_targets(&mut game.rng.gameplay);
            (native, Seat { player, rolls })
        })
        .collect();
    game.systems.diplomacy.first_impressions = FirstImpressions {
        seats,
        active: BTreeMap::new(),
    };
}

pub(crate) fn bind_free_cities(game: &mut Game, player: PlayerId) {
    let state = &mut game.systems.diplomacy.first_impressions;
    // Authored scenarios can reuse an existing player as the Free Cities faction.
    if state.native_seat(player).is_some() {
        return;
    }
    if let Some(seat) = state.seats.get_mut(&FREE_CITIES_SEAT) {
        seat.player.get_or_insert(player);
    }
}

impl FirstImpressions {
    pub(super) fn is_empty(&self) -> bool {
        self.seats.is_empty() && self.active.is_empty()
    }

    fn native_seat(&self, player: PlayerId) -> Option<u8> {
        self.seats
            .iter()
            .find_map(|(&native, seat)| (seat.player == Some(player)).then_some(native))
    }

    fn ordinary_seat(&self, player: PlayerId) -> Option<u8> {
        self.native_seat(player)
            .filter(|&seat| seat < FREE_CITIES_SEAT)
    }

    fn modifier(&self, owner: PlayerId, subject: PlayerId) -> Option<i8> {
        Some(self.active.get(&owner)?.get(&subject)?.modifier)
    }
}

fn base_modifier(roll: u8) -> i8 {
    (u16::from(roll) * 7 / 100) as i8 - 3
}

fn is_major(player: Option<&Player>) -> bool {
    player.is_some_and(|player| player.kind == PlayerKind::Major)
}

pub(crate) fn on_contact(game: &mut Game, owner: PlayerId, subject: PlayerId) {
    if owner == subject
        || game.players.get(owner).is_none_or(|player| {
            !player.alive || player.kind != PlayerKind::Major || !player.met.contains(&subject)
        })
        || game
            .players
            .get(subject)
            .is_none_or(|player| !player.alive || player.kind != PlayerKind::Major)
    {
        return;
    }
    let state = &mut game.systems.diplomacy.first_impressions;
    let (Some(owner_seat), Some(subject_seat)) =
        (state.ordinary_seat(owner), state.ordinary_seat(subject))
    else {
        return;
    };
    let Some(&roll) = state.seats[&owner_seat]
        .rolls
        .get(usize::from(subject_seat))
    else {
        return;
    };
    let mut modifier = base_modifier(roll);
    let (human, level) = match game.world.difficulty {
        Some(settings) => (Some(settings.human_player), settings.level),
        None => (
            state.seats.get(&0).and_then(|seat| seat.player),
            GameDifficulty::Prince,
        ),
    };
    if Some(subject) == human {
        modifier += 2 - level.diplomacy_index();
    }
    state
        .active
        .entry(owner)
        .or_default()
        .entry(subject)
        .or_insert(Impression {
            modifier,
            activations: 0,
        });
}

pub(crate) fn on_activation(game: &mut Game, owner: PlayerId) {
    if !is_major(game.players.get(owner)) {
        return;
    }
    let Some(active) = game
        .systems
        .diplomacy
        .first_impressions
        .active
        .get_mut(&owner)
    else {
        return;
    };
    for (&subject, impression) in active {
        if impression.modifier == 0 || !is_major(game.players.get(subject)) {
            continue;
        }
        impression.activations += 1;
        if impression.activations == DECAY_ACTIVATIONS {
            impression.modifier -= impression.modifier.signum();
            impression.activations = 0;
        }
    }
}

pub(crate) fn first_impression(game: &Game, owner: PlayerId, subject: PlayerId) -> Option<i8> {
    if !is_major(game.players.get(owner)) || !is_major(game.players.get(subject)) {
        return None;
    }
    let state = &game.systems.diplomacy.first_impressions;
    let modifier = state.modifier(owner, subject)?;
    state.ordinary_seat(owner)?;
    state.ordinary_seat(subject)?;
    Some(modifier)
}

pub(super) fn validate(game: &Game) -> Result<(), String> {
    let state = &game.systems.diplomacy.first_impressions;
    if !state.seats.is_empty()
        && (!state.seats.contains_key(&FREE_CITIES_SEAT)
            || !state.seats.contains_key(&BARBARIAN_SEAT))
    {
        return Err("missing reserved Diplomatic First Impressions seat".into());
    }
    // These are the setup seats. A scenario can change a player's current
    // faction without changing the identity that occupied the seat at setup.
    let mut players = BTreeSet::new();
    let mut ordinary_players = BTreeSet::new();
    for (&native, seat) in &state.seats {
        if native >= NATIVE_SEATS
            || seat.rolls.len() != usize::from(NATIVE_SEATS)
            || seat.rolls.iter().any(|&roll| roll >= 100)
            || (native < FREE_CITIES_SEAT && seat.player.is_none())
        {
            return Err("invalid Diplomatic First Impressions seat".into());
        }
        if let Some(id) = seat.player {
            if !game.players.contains(id) || !players.insert(id) {
                return Err("invalid Diplomatic First Impressions participant".into());
            }
            if native < FREE_CITIES_SEAT {
                ordinary_players.insert(id);
            }
        }
    }
    for (&owner, active) in &state.active {
        if !ordinary_players.contains(&owner)
            || active.iter().any(|(&subject, impression)| {
                owner == subject
                    || !ordinary_players.contains(&subject)
                    || !(-8..=5).contains(&impression.modifier)
                    || impression.activations >= DECAY_ACTIVATIONS
            })
        {
            return Err("invalid active Diplomatic First Impression".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
