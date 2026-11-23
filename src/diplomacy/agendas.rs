use crate::{
    ids::PlayerId,
    model::{Game, PlayerKind},
    rng::Rng,
};
use serde::{Deserialize, Serialize};

mod historical;
pub use historical::HistoricalAgenda;
pub(crate) use historical::historical_agenda;

macro_rules! ancient_agendas {
    ($($agenda:ident, $key:literal, $name:literal;)+) => {
        /// A randomly assigned agenda from the stock Ancient Start pool.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum HiddenAgenda {
            $(#[serde(rename = $key)] $agenda,)+
        }

        impl HiddenAgenda {
            pub fn name(self) -> &'static str {
                match self { $(Self::$agenda => $name,)+ }
            }
        }

        const ANCIENT_POOL: &[HiddenAgenda] = &[$(HiddenAgenda::$agenda,)+];
    };
}

// Early-only definitions come first, followed by definitions available in any era.
ancient_agendas! {
    CityStateProtector, "AGENDA_CITY_STATE_PROTECTOR", "City-State Protector";
    Civilized, "AGENDA_CIVILIZED", "Civilized";
    Devout, "AGENDA_DEVOUT", "Devout";
    Explorer, "AGENDA_EXPLORER", "Explorer";
    Pillager, "AGENDA_PILLAGER", "Pillager";
    Exploitative, "AGENDA_EXPLOITATIVE", "Exploitative";
    FunLoving, "AGENDA_FUN_LOVING", "Fun-Loving";
    GreatPersonAdvocate, "AGENDA_GREAT_PERSON_ADVOCATE", "Great Person Advocate";
    HeavyIndustry, "AGENDA_INDUSTRIALIST", "Heavy Industry";
    MoneyGrubber, "AGENDA_MONEY_GRUBBER", "Money Grubber";
    Paranoid, "AGENDA_PARANOID", "Paranoid";
    Populous, "AGENDA_POPULOUS", "Populous";
    StandingArmy, "AGENDA_STANDING_ARMY", "Standing Army";
    WonderAdvocate, "AGENDA_WONDER_ADVOCATE", "Wonder Advocate";
    CityStateAlly, "AGENDA_CITY_STATE_ALLY", "City-State Ally";
    Gossip, "AGENDA_GOSSIP", "Gossip";
    Sycophant, "AGENDA_SYCOPHANT", "Sycophant";
    Sympathizer, "AGENDA_SYMPATHIZER", "Sympathizer";
    Expansionist, "AGENDA_EXPANSIONIST", "Expansionist";
    GreatWhiteFleet, "AGENDA_GREAT_WHITE_FLEET", "Great White Fleet";
}

/// The agendas disclosed for a major civilization's leader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaderAgendas {
    pub historical: Option<HistoricalAgenda>,
    pub hidden: Option<HiddenAgenda>,
}

use HiddenAgenda::*;

pub(crate) const OPEN_VISIBILITY: i32 = 2;
const DRAW_ATTEMPTS: usize = 5;

type Weights = [u32; ANCIENT_POOL.len()];

fn preferences(leader: &str) -> &'static [(HiddenAgenda, u32)] {
    match leader {
        "gandhi" => &[(Populous, 20)],
        "kristina" => &[(GreatPersonAdvocate, 20)],
        "catherine_de_medici" => &[(Gossip, 15)],
        "gorgo" | "philip_ii" | "peter" => &[(Sycophant, 10)],
        "lautaro" | "genghis_khan" | "jayavarman_vii" | "jadwiga" => &[(Sympathizer, 10)],
        "ludwig_ii" => &[(WonderAdvocate, 33)],
        _ => &[],
    }
}

fn weights(preferences: &[(HiddenAgenda, u32)]) -> Weights {
    let mut weights = [1; ANCIENT_POOL.len()];
    let preferred: Vec<_> = preferences
        .iter()
        .filter_map(|(agenda, percent)| {
            let index = ANCIENT_POOL
                .iter()
                .position(|candidate| candidate == agenda)?;
            Some((index, *percent))
        })
        .collect();
    // All eligible preferred entries share the same non-preferred weight.
    let remaining_percent = 100 - preferred.iter().map(|&(_, percent)| percent).sum::<u32>();
    let remaining_weight = (ANCIENT_POOL.len() - preferred.len()) as u32;
    for (index, percent) in preferred {
        weights[index] = (percent * remaining_weight / remaining_percent).max(1);
    }
    weights
}

fn select(rng: &mut Rng, weights: &Weights, exclusions: &[HiddenAgenda]) -> Option<HiddenAgenda> {
    // Check incompatibility after drawing so rejected agendas retain their tickets.
    let total = weights.iter().sum();
    for _ in 0..DRAW_ATTEMPTS {
        let mut ticket = rng.below(total)?;
        for (agenda, &weight) in ANCIENT_POOL.iter().zip(weights) {
            if ticket < weight {
                if !exclusions.contains(agenda) {
                    return Some(*agenda);
                }
                break;
            }
            ticket -= weight;
        }
    }
    ANCIENT_POOL
        .iter()
        .copied()
        .zip(weights)
        .find_map(|(agenda, &weight)| {
            (weight > 0 && !exclusions.contains(&agenda)).then_some(agenda)
        })
}

pub(crate) fn initialize(game: &mut Game) {
    if game.ruleset_id != crate::content::STOCK_RULESET_ID || !game.world.start_era.is_ancient() {
        return;
    }
    // Setup inserts majors in ascending native seat order.
    for (id, player) in game.players.iter() {
        if player.kind != PlayerKind::Major || !player.alive {
            continue;
        }
        let historical = historical_agenda(&player.leader);
        let exclusions = historical.map_or(&[][..], HistoricalAgenda::ancient_exclusions);
        let weights = weights(preferences(&player.leader));
        if let Some(hidden) = select(&mut game.rng.gameplay, &weights, exclusions) {
            game.systems.diplomacy.hidden_agendas.insert(id, hidden);
        }
    }
}

pub(crate) fn hidden_agenda(game: &Game, subject: PlayerId) -> Option<HiddenAgenda> {
    game.systems.diplomacy.hidden_agendas.get(&subject).copied()
}

pub(super) fn validate(game: &Game) -> Result<(), String> {
    if game
        .systems
        .diplomacy
        .hidden_agendas
        .keys()
        .any(|&id| !game.players.contains(id))
    {
        return Err("invalid Hidden Agenda owner".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
