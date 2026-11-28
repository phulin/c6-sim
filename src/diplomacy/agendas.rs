use crate::model::LeaderKind;
use crate::research::membership::CivicId;
use crate::{
    ids::PlayerId,
    model::{Era, Game, PlayerKind},
    rng::Rng,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

mod historical;
pub use historical::HistoricalAgenda;
pub(crate) use historical::historical_agenda;

// The picker concatenates the era-specific group with the group available in any era.
macro_rules! stock_hidden_agendas {
    (
        early { $($early:ident, $early_key:literal, $early_name:literal;)+ }
        late { $($late:ident, $late_key:literal, $late_name:literal;)+ }
        any { $($any:ident, $any_key:literal, $any_name:literal;)+ }
    ) => {
        /// A randomly assigned agenda in the stock Gathering Storm rules.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum HiddenAgenda {
            $(#[serde(rename = $early_key)] $early,)+
            $(#[serde(rename = $late_key)] $late,)+
            $(#[serde(rename = $any_key)] $any,)+
        }

        impl HiddenAgenda {
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$early => $early_name,)+
                    $(Self::$late => $late_name,)+
                    $(Self::$any => $any_name,)+
                }
            }
        }

        const ANCIENT_POOL: &[HiddenAgenda] = &[$(HiddenAgenda::$early,)+ $(HiddenAgenda::$any,)+];
        const NATIONALISM_POOL: &[HiddenAgenda] = &[$(HiddenAgenda::$late,)+ $(HiddenAgenda::$any,)+];
    };
}

stock_hidden_agendas! {
    early {
        CityStateProtector, "AGENDA_CITY_STATE_PROTECTOR", "City-State Protector";
        Civilized, "AGENDA_CIVILIZED", "Civilized";
        Devout, "AGENDA_DEVOUT", "Devout";
        Explorer, "AGENDA_EXPLORER", "Explorer";
        Pillager, "AGENDA_PILLAGER", "Pillager";
    }
    late {
        AirPower, "AGENDA_AIRPOWER", "Air Power";
        Cultured, "AGENDA_CULTURED", "Cultured";
        Darwinist, "AGENDA_DARWINIST", "Darwinist";
        Environmentalist, "AGENDA_ENVIRONMENTALIST", "Environmentalist";
        Ideologue, "AGENDA_IDEOLOGUE", "Ideologue";
        NukeLover, "AGENDA_NUKE_LOVER", "Nuke Happy";
        Technophile, "AGENDA_TECHNOPHILE", "Technophile";
        Demagogue, "AGENDA_DEMAGOGUE", "Demagogue";
        DestinationCiv, "AGENDA_DESTINATION_CIV", "Destination Civ";
        FlatEarther, "AGENDA_FLAT_EARTHER", "Flat Earther";
        Intolerant, "AGENDA_INTOLERANT", "Intolerant";
        Libertarian, "AGENDA_LIBERTARIAN", "Libertarian";
        Turtler, "AGENDA_TURTLER", "Turtler";
        Zealot, "AGENDA_ZEALOT", "Zealot";
    }
    any {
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
}

/// The Diplomatic Visibility required to identify a Hidden Agenda.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgendaVisibility {
    Open,
    Secret,
}

impl AgendaVisibility {
    pub(super) const fn level(self) -> i32 {
        match self {
            Self::Open => 2,
            Self::Secret => 3,
        }
    }
}

/// A Hidden Agenda and the Diplomatic Visibility required to identify it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HiddenAgendaAssignment {
    pub agenda: HiddenAgenda,
    pub visibility: AgendaVisibility,
}

/// The agendas disclosed for a major civilization's leader.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaderAgendas {
    pub historical: Option<HistoricalAgenda>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<HiddenAgendaAssignment>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct HiddenAgendaAssignments(Vec<HiddenAgendaAssignment>);

impl HiddenAgendaAssignments {
    pub(super) fn as_slice(&self) -> &[HiddenAgendaAssignment] {
        &self.0
    }

    pub(super) fn contains(&self, agenda: HiddenAgenda) -> bool {
        self.0.iter().any(|assignment| assignment.agenda == agenda)
    }

    pub(super) fn push(&mut self, agenda: HiddenAgenda, visibility: AgendaVisibility) {
        self.0.push(HiddenAgendaAssignment { agenda, visibility });
    }
}

impl Serialize for HiddenAgendaAssignments {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let [
            HiddenAgendaAssignment {
                agenda,
                visibility: AgendaVisibility::Open,
            },
        ] = self.as_slice()
        {
            // Preserve the snapshot representation for the original Ancient-only assignment.
            agenda.serialize(serializer)
        } else {
            self.0.serialize(serializer)
        }
    }
}

impl<'de> Deserialize<'de> for HiddenAgendaAssignments {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum StoredAssignments {
            Legacy(HiddenAgenda),
            Ordered(Vec<HiddenAgendaAssignment>),
        }

        Ok(match StoredAssignments::deserialize(deserializer)? {
            StoredAssignments::Legacy(agenda) => Self(vec![HiddenAgendaAssignment {
                agenda,
                visibility: AgendaVisibility::Open,
            }]),
            StoredAssignments::Ordered(assignments) => Self(assignments),
        })
    }
}

use HiddenAgenda::*;

fn pool(visibility: AgendaVisibility) -> &'static [HiddenAgenda] {
    match visibility {
        AgendaVisibility::Open => ANCIENT_POOL,
        AgendaVisibility::Secret => NATIONALISM_POOL,
    }
}

const DRAW_ATTEMPTS: usize = 5;

fn preferences(leader: Option<LeaderKind>) -> &'static [(HiddenAgenda, u32)] {
    match leader {
        Some(LeaderKind::Gandhi) => &[(NukeLover, 70), (Populous, 20)],
        Some(LeaderKind::TeddyRoosevelt) => &[(Environmentalist, 33)],
        Some(LeaderKind::Kristina) => &[(GreatPersonAdvocate, 20)],
        Some(LeaderKind::CatherineDeMedici) => &[(Gossip, 15)],
        Some(LeaderKind::Gorgo) | Some(LeaderKind::PhilipIi) | Some(LeaderKind::Peter) => {
            &[(Sycophant, 10)]
        }
        Some(LeaderKind::Lautaro)
        | Some(LeaderKind::GenghisKhan)
        | Some(LeaderKind::JayavarmanVii)
        | Some(LeaderKind::Jadwiga) => &[(Sympathizer, 10)],
        Some(LeaderKind::LudwigIi) => &[(WonderAdvocate, 33)],
        _ => &[],
    }
}

fn weights(pool: &[HiddenAgenda], preferences: &[(HiddenAgenda, u32)]) -> Vec<u32> {
    let mut weights = vec![1; pool.len()];
    let preferred: Vec<_> = preferences
        .iter()
        .filter_map(|(agenda, percent)| {
            let index = pool.iter().position(|candidate| candidate == agenda)?;
            Some((index, *percent))
        })
        .collect();
    // All eligible preferred entries share the same non-preferred weight.
    let remaining_percent = 100 - preferred.iter().map(|&(_, percent)| percent).sum::<u32>();
    let remaining_weight = (pool.len() - preferred.len()) as u32;
    for (index, percent) in preferred {
        weights[index] = (percent * remaining_weight / remaining_percent).max(1);
    }
    weights
}

fn select(
    rng: &mut Rng,
    pool: &[HiddenAgenda],
    weights: &[u32],
    allowed: impl Fn(HiddenAgenda) -> bool,
    assigned: impl Fn(HiddenAgenda) -> bool,
) -> Option<HiddenAgenda> {
    // Check incompatibility after drawing so rejected agendas retain their tickets.
    let total = weights.iter().sum();
    'draw: for _ in 0..DRAW_ATTEMPTS {
        let mut ticket = rng.below(total)?;
        for (&agenda, &weight) in pool.iter().zip(weights) {
            if ticket < weight {
                if !allowed(agenda) {
                    continue 'draw;
                }
                if assigned(agenda) {
                    break 'draw;
                }
                return Some(agenda);
            }
            ticket -= weight;
        }
    }
    pool.iter()
        .copied()
        .zip(weights)
        .filter(|&(_, &weight)| weight > 0)
        .filter_map(|(agenda, _)| fallback_candidate(agenda))
        .find(|&agenda| allowed(agenda) && !assigned(agenda))
}

fn conflicts_with_assigned(agenda: HiddenAgenda, assigned: &HiddenAgendaAssignments) -> bool {
    match agenda {
        Environmentalist => assigned.contains(Exploitative),
        Exploitative => assigned.contains(Environmentalist),
        Paranoid => assigned.contains(GreatWhiteFleet),
        GreatWhiteFleet => assigned.contains(Paranoid),
        Sycophant => assigned.contains(Sympathizer),
        Sympathizer => assigned.contains(Sycophant),
        _ => false,
    }
}

fn available_in_nationalism_pool(game: &Game, agenda: HiddenAgenda) -> bool {
    if game.world.start_era.era() >= Era::Industrial && matches!(agenda, Intolerant | Zealot) {
        return false;
    }
    let cap = match agenda {
        Darwinist => 3,
        _ => 2,
    };
    // The randomized and historical identifiers are distinct in the stock catalog.
    // Defeated majors retain their assignment and still count toward the limit.
    game.systems
        .diplomacy
        .hidden_agendas
        .iter()
        .filter(|&(id, assignments)| {
            assignments.contains(agenda)
                && game
                    .players
                    .get(*id)
                    .is_some_and(|player| player.kind == PlayerKind::Major)
        })
        .take(cap)
        .count()
        < cap
}

fn fallback_candidate(agenda: HiddenAgenda) -> Option<HiddenAgenda> {
    // The fallback reads a different definition index from the weighted draw.
    // Skip entries whose mapped index has no agenda definition.
    Some(match agenda {
        CityStateProtector | Civilized | Devout | Explorer | AirPower | Cultured | Darwinist
        | Environmentalist | Ideologue | Exploitative | FunLoving | GreatPersonAdvocate
        | HeavyIndustry | MoneyGrubber => agenda,
        NukeLover => Paranoid,
        Technophile => WonderAdvocate,
        Paranoid => Populous,
        Populous => StandingArmy,
        StandingArmy => Technophile,
        WonderAdvocate => Gossip,
        CityStateAlly => GreatWhiteFleet,
        _ => return None,
    })
}

const NATIONALISM: CivicId = CivicId::Nationalism;

pub(crate) fn initialize(game: &mut Game) {
    // Setup inserts majors in ascending native seat order.
    let majors: Vec<_> = game
        .players
        .iter()
        .filter_map(|(id, player)| (player.kind == PlayerKind::Major && player.alive).then_some(id))
        .collect();
    for &id in &majors {
        assign(game, id, AgendaVisibility::Open);
    }
    // Later starts grant prior-era civics directly as initial conditions.
    for id in majors {
        on_civic_completed(game, id, NATIONALISM);
    }
}

pub(super) fn on_civic_completed(game: &mut Game, actor: PlayerId, key: CivicId) {
    if key == NATIONALISM
        && game.players.get(actor).is_some_and(|player| {
            player.kind == PlayerKind::Major && player.alive && player.civics.contains(&key)
        })
    {
        assign(game, actor, AgendaVisibility::Secret);
    }
}

fn assign(game: &mut Game, actor: PlayerId, visibility: AgendaVisibility) {
    let leader = game.players.get(actor).unwrap().leader;
    let state = &game.systems.diplomacy;
    let assigned = state.hidden_agendas.get(&actor);
    if assigned.is_some_and(|assignments| {
        assignments
            .as_slice()
            .iter()
            .any(|agenda| agenda.visibility == visibility)
    }) {
        return;
    }
    let pool: Vec<_> = pool(visibility)
        .iter()
        .copied()
        .filter(|&agenda| {
            visibility == AgendaVisibility::Open || available_in_nationalism_pool(game, agenda)
        })
        .collect();
    let historical = leader.map(historical_agenda);
    let exclusions = historical.map_or(&[][..], HistoricalAgenda::exclusions);
    let weights = weights(&pool, preferences(leader));
    let hidden = select(
        &mut game.rng.gameplay,
        &pool,
        &weights,
        |agenda| {
            !exclusions.contains(&agenda)
                && !assigned.is_some_and(|assignments| conflicts_with_assigned(agenda, assignments))
        },
        |agenda| assigned.is_some_and(|assignments| assignments.contains(agenda)),
    );
    if let Some(hidden) = hidden {
        game.systems
            .diplomacy
            .hidden_agendas
            .entry(actor)
            .or_default()
            .push(hidden, visibility);
    }
}

pub(super) fn hidden_agendas(game: &Game, subject: PlayerId) -> &[HiddenAgendaAssignment] {
    game.systems
        .diplomacy
        .hidden_agendas
        .get(&subject)
        .map_or(&[], HiddenAgendaAssignments::as_slice)
}

pub(super) fn has_hidden_agenda(game: &Game, owner: PlayerId, agenda: HiddenAgenda) -> bool {
    game.systems
        .diplomacy
        .hidden_agendas
        .get(&owner)
        .is_some_and(|assignments| assignments.contains(agenda))
}

pub(crate) fn disclosed_hidden_agendas(
    game: &Game,
    observer: PlayerId,
    subject: PlayerId,
) -> Vec<HiddenAgendaAssignment> {
    let visibility = super::diplomatic_visibility(game, observer, subject);
    hidden_agendas(game, subject)
        .iter()
        .copied()
        .filter(|assignment| visibility >= assignment.visibility.level())
        .collect()
}

pub(super) fn validate(game: &Game) -> Result<(), String> {
    for (&owner, assignments) in &game.systems.diplomacy.hidden_agendas {
        if !game.players.contains(owner) {
            return Err("invalid Hidden Agenda owner".into());
        }
        let assignments = assignments.as_slice();
        let ordered = match assignments {
            [_] => true,
            [first, second] => {
                first.visibility == AgendaVisibility::Open
                    && second.visibility == AgendaVisibility::Secret
                    && first.agenda != second.agenda
            }
            _ => false,
        };
        if !ordered
            || assignments.iter().any(|assignment| {
                let pool = pool(assignment.visibility);
                !pool.contains(&assignment.agenda)
                    && !pool
                        .iter()
                        .copied()
                        .any(|candidate| fallback_candidate(candidate) == Some(assignment.agenda))
            })
        {
            return Err("invalid Hidden Agenda assignments".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
