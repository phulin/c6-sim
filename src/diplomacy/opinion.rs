use super::{HiddenAgenda, agendas, diplomatic_visibility, first_impressions};
use crate::{
    geography::natural_wonder_at,
    ids::PlayerId,
    model::{Game, Player, PlayerKind, Terrain},
    store::Store,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const AGENDA_DELAY: u32 = 30;
const Q8_ONE: u64 = 256;
const LIMITED_VISIBILITY: i32 = 1;

/// A reason for a major civilization's diplomatic opinion of another major.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpinionSource {
    FirstImpression,
    HiddenAgenda(HiddenAgenda),
}

/// A signed modifier and the reason disclosed to its subject.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct OpinionContribution {
    /// The source identity is present when the viewer has enough Diplomatic Visibility.
    pub source: Option<OpinionSource>,
    pub modifier: i8,
    pub reason: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct AgendaObservations {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    contacts: BTreeMap<PlayerId, BTreeMap<PlayerId, AgendaContact>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    exploitative: BTreeMap<PlayerId, BTreeMap<PlayerId, ExploitativeHistory>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct AgendaContact {
    turn: u32,
    /// The owner has started an activation at least 30 turns after contact.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    eligible: bool,
    /// Exploitative publishes a fresh score at each eligible owner activation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    exploitative_modifier: Option<i8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct ExploitativeHistory {
    removals: u64,
    national_parks: u64,
}

impl AgendaObservations {
    pub(super) fn is_empty(&self) -> bool {
        self.contacts.is_empty() && self.exploitative.is_empty()
    }

    fn contact(&self, owner: PlayerId, subject: PlayerId) -> Option<&AgendaContact> {
        self.contacts.get(&owner)?.get(&subject)
    }

    fn exploitative_history(
        &self,
        owner: PlayerId,
        subject: PlayerId,
    ) -> Option<&ExploitativeHistory> {
        self.exploitative.get(&owner)?.get(&subject)
    }
}

fn major_contact(game: &Game, owner: PlayerId, subject: PlayerId) -> bool {
    owner != subject
        && game.players.get(owner).is_some_and(|player| {
            player.alive && player.kind == PlayerKind::Major && player.met.contains(&subject)
        })
        && game
            .players
            .get(subject)
            .is_some_and(|player| player.alive && player.kind == PlayerKind::Major)
}

pub(super) fn on_contact(game: &mut Game, owner: PlayerId, subject: PlayerId) {
    if game.ruleset_id == crate::content::STOCK_RULESET_ID && major_contact(game, owner, subject) {
        game.systems
            .diplomacy
            .agenda_observations
            .contacts
            .entry(owner)
            .or_default()
            .entry(subject)
            .or_insert(AgendaContact {
                turn: game.turn,
                eligible: false,
                exploitative_modifier: None,
            });
    }
}

pub(crate) fn on_activation(game: &mut Game, owner: PlayerId) {
    let Some(agenda @ (HiddenAgenda::Populous | HiddenAgenda::Exploitative)) =
        agendas::hidden_agenda(game, owner)
    else {
        return;
    };
    let state = &game.systems.diplomacy.agenda_observations;
    let Some(contacts) = state.contacts.get(&owner) else {
        return;
    };
    let updates: Vec<_> = contacts
        .iter()
        .filter(|&(&subject, contact)| {
            game.turn.saturating_sub(contact.turn) >= AGENDA_DELAY
                && major_contact(game, owner, subject)
        })
        .map(|(&subject, _)| {
            let modifier = (agenda == HiddenAgenda::Exploitative).then(|| {
                exploitative(
                    improvement_percent(game, subject),
                    state.exploitative_history(owner, subject),
                )
            });
            (subject, modifier)
        })
        .collect();
    let contacts = game
        .systems
        .diplomacy
        .agenda_observations
        .contacts
        .get_mut(&owner)
        .unwrap();
    for (subject, modifier) in updates {
        let contact = contacts.get_mut(&subject).unwrap();
        contact.eligible = true;
        contact.exploitative_modifier = modifier;
    }
}

pub(crate) fn on_feature_removal(
    players: &Store<PlayerId, Player>,
    state: &mut super::State,
    subject: Option<PlayerId>,
) {
    if let Some(subject) = subject {
        record_observation(players, state, subject, |history| &mut history.removals);
    }
}

pub(crate) fn on_national_park(game: &mut Game, subject: PlayerId) {
    record_observation(
        &game.players,
        &mut game.systems.diplomacy,
        subject,
        |history| &mut history.national_parks,
    );
}

fn record_observation(
    players: &Store<PlayerId, Player>,
    state: &mut super::State,
    subject: PlayerId,
    counter: impl Fn(&mut ExploitativeHistory) -> &mut u64,
) {
    for (&owner, &agenda) in &state.hidden_agendas {
        if agenda == HiddenAgenda::Exploitative
            && owner != subject
            && players
                .get(owner)
                .is_some_and(|player| player.met.contains(&subject))
        {
            let history = state
                .agenda_observations
                .exploitative
                .entry(owner)
                .or_default()
                .entry(subject)
                .or_default();
            let count = counter(history);
            *count = count.saturating_add(1);
        }
    }
}

pub(super) fn validate(game: &Game) -> Result<(), String> {
    let state = &game.systems.diplomacy.agenda_observations;
    for (&owner, subjects) in &state.contacts {
        if !game.players.contains(owner)
            || subjects.iter().any(|(&subject, contact)| {
                subject == owner
                    || !game.players.contains(subject)
                    || contact.turn > game.turn
                    || contact.eligible && game.turn - contact.turn < AGENDA_DELAY
                    || contact.exploitative_modifier.is_some_and(|modifier| {
                        !contact.eligible
                            || agendas::hidden_agenda(game, owner)
                                != Some(HiddenAgenda::Exploitative)
                            || ![-10, 0, 10].contains(&modifier)
                    })
            })
        {
            return Err("invalid diplomatic agenda contact".into());
        }
    }
    for (&owner, subjects) in &state.exploitative {
        if agendas::hidden_agenda(game, owner) != Some(HiddenAgenda::Exploitative)
            || subjects.iter().any(|(&subject, history)| {
                subject == owner
                    || !game.players.contains(subject)
                    || (history.removals == 0 && history.national_parks == 0)
            })
        {
            return Err("invalid Exploitative agenda observations".into());
        }
    }
    Ok(())
}

pub(crate) fn contributions(
    game: &Game,
    owner: PlayerId,
    subject: PlayerId,
) -> impl Iterator<Item = (OpinionSource, i8)> {
    let (impression, agenda) = if major_contact(game, owner, subject) {
        let impression = first_impressions::first_impression(game, owner, subject)
            .map(|modifier| (OpinionSource::FirstImpression, modifier));
        (impression, hidden_agenda_contribution(game, owner, subject))
    } else {
        (None, None)
    };
    [impression, agenda]
        .into_iter()
        .flatten()
        .filter(|&(_, modifier)| modifier != 0)
}

fn hidden_agenda_contribution(
    game: &Game,
    owner: PlayerId,
    subject: PlayerId,
) -> Option<(OpinionSource, i8)> {
    if game.ruleset_id != crate::content::STOCK_RULESET_ID {
        return None;
    }
    let state = &game.systems.diplomacy.agenda_observations;
    let contact = state.contact(owner, subject)?;
    if !contact.eligible {
        return None;
    }
    let agenda = agendas::hidden_agenda(game, owner)?;
    let modifier = match agenda {
        HiddenAgenda::Populous => populous(population(game, owner), population(game, subject)),
        HiddenAgenda::Exploitative => contact.exploitative_modifier?,
        _ => return None,
    };
    Some((OpinionSource::HiddenAgenda(agenda), modifier))
}

pub(crate) fn observed_contributions(
    game: &Game,
    subject: PlayerId,
    owner: PlayerId,
) -> Option<Vec<OpinionContribution>> {
    if !major_contact(game, subject, owner) {
        return None;
    }
    let visibility = diplomatic_visibility(game, subject, owner);
    let mut observed: Vec<_> = contributions(game, owner, subject)
        .map(|(source, modifier)| {
            let source_visibility = match source {
                OpinionSource::FirstImpression => LIMITED_VISIBILITY,
                OpinionSource::HiddenAgenda(_) => agendas::OPEN_VISIBILITY,
            };
            OpinionContribution {
                source: (visibility >= source_visibility).then_some(source),
                modifier,
                reason: if visibility >= LIMITED_VISIBILITY {
                    reason(source, modifier)
                } else {
                    "Unknown Reason"
                },
            }
        })
        .collect();
    observed.sort_by_key(|contribution| std::cmp::Reverse(contribution.modifier));
    Some(observed)
}

fn reason(source: OpinionSource, modifier: i8) -> &'static str {
    match source {
        OpinionSource::FirstImpression => "First impressions of you",
        OpinionSource::HiddenAgenda(HiddenAgenda::Populous) if modifier > 0 => {
            "They are pleased to see a civilization with high population"
        }
        OpinionSource::HiddenAgenda(HiddenAgenda::Populous) => {
            "They dislike civilizations with low population"
        }
        OpinionSource::HiddenAgenda(HiddenAgenda::Exploitative) => "Your development of your land",
        OpinionSource::HiddenAgenda(_) => "Unknown Reason",
    }
}

fn population(game: &Game, player: PlayerId) -> u64 {
    game.cities
        .iter()
        .filter(|(_, city)| city.owner == player)
        .map(|(_, city)| u64::from(city.population))
        .sum()
}

fn populous(owner: u64, subject: u64) -> i8 {
    if owner.abs_diff(subject) < 3 {
        return 0;
    }
    // The two separately parsed thresholds floor to +281 and -282 in Q8.
    if subject as f32 >= owner as f32 * (281.0 / 256.0) {
        6
    } else if owner as f32 >= subject as f32 * (282.0 / 256.0) {
        -6
    } else {
        0
    }
}

fn improvement_percent(game: &Game, subject: PlayerId) -> u64 {
    let mut eligible = 0;
    let mut improved = 0;
    for plot in game
        .cities
        .iter()
        .filter(|(_, city)| city.owner == subject)
        .flat_map(|(_, city)| city.territory.iter().copied())
    {
        if let Some(tile) = game.board.get(plot)
            && tile.district.is_none()
            && tile.terrain != Terrain::Mountain
            && natural_wonder_at(game, plot).is_none()
        {
            eligible += 1;
            improved += u64::from(tile.improvement.is_some());
        }
    }
    if eligible == 0 {
        return 0;
    }
    (Q8_ONE * improved / eligible) * 100 / Q8_ONE
}

fn exploitative(percent: u64, history: Option<&ExploitativeHistory>) -> i8 {
    let mut score = match percent {
        76.. => 9,
        0..35 => -9,
        _ => 0,
    };
    if let Some(history) = history {
        score += i128::from(history.removals) - 10 * i128::from(history.national_parks);
    }
    if score.abs() < 15 {
        0
    } else {
        score.clamp(-10, 10) as i8
    }
}

#[cfg(test)]
mod tests;
