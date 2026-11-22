//! Approximate deterministic domain mechanics. All major-player selections are commands.
mod score;
mod state;
mod upkeep;
mod victory;
use crate::{ids::*, model::*, rules::Ruleset};
pub(crate) use score::scoring_breakdowns;
pub use score::{ScoreBreakdown, score_breakdown};
use serde::{Deserialize, Serialize};
pub use state::*;
pub use upkeep::{on_player_turn, on_round};
pub(crate) use upkeep::{settle_end_turn, settle_post_city_economy, settle_round_start};
pub(crate) use victory::{
    DIPLOMATIC_VICTORY_POINT_GOAL, domination_capital_counts, religious_majority_counts,
    victories_at_activation, victory_after_action,
};
pub use victory::{ScienceVictoryMilestone, victories};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptureDisposition {
    Keep,
    Raze,
    Liberate,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
// Public commands keep their direct payloads to avoid allocation during enumeration.
#[allow(clippy::large_enum_variant)]
pub enum SystemCommand {
    Trade(crate::trade::Command),
    Civilization(crate::civilization::complete::Command),
    RockBand(crate::rock_bands::Command),
    ResolveCapturedCity {
        city: CityId,
        disposition: CaptureDisposition,
    },
    Espionage(crate::espionage::Command),
    Congress(crate::congress::Command),
    Air(crate::air::Command),
    CityEconomy(crate::city_economy::Command),
    Tactics(crate::tactics::Command),
    Religion(crate::religion::Command),
    Culture(crate::culture::Command),
    Diplomacy(crate::diplomacy::Command),
    Environment(crate::environment::Command),
    EstablishTradeRoute {
        from: CityId,
        to: CityId,
    },
    DeclareWar {
        target: PlayerId,
    },
    ProposeDeal {
        target: PlayerId,
        gold: i32,
        open_borders: bool,
        peace: bool,
    },
    RespondDeal {
        deal: u32,
        accept: bool,
    },
    SendEnvoy {
        city_state: PlayerId,
    },
    FoundReligion {
        city: CityId,
        name: String,
    },
    SpreadReligion {
        unit: UnitId,
        city: CityId,
    },
    RecruitGreatPerson,
    AppointGovernor {
        city: CityId,
    },
    CongressVote {
        candidate: PlayerId,
        votes: u32,
    },
}
pub fn is_at_war(game: &Game, a: PlayerId, b: PlayerId) -> bool {
    if a == b {
        return false;
    }
    let barbarian = |id| {
        game.players
            .get(id)
            .is_some_and(|p| matches!(p.kind, PlayerKind::Barbarian | PlayerKind::FreeCities))
    };
    barbarian(a) || barbarian(b) || game.diplomacy.relation(a, b).is_some_and(|r| r.at_war)
}
pub fn has_open_borders(rules: &Ruleset, game: &Game, owner: PlayerId, visitor: PlayerId) -> bool {
    crate::diplomacy::has_open_borders(rules, game, owner, visitor)
}
pub fn suzerain(game: &Game, city_state: PlayerId) -> Option<PlayerId> {
    crate::diplomacy::suzerain(game, city_state)
}

pub fn trade_capacity(rules: &Ruleset, game: &Game, actor: PlayerId) -> usize {
    crate::query::trade_capacity(rules, game, actor)
}
/// Prepare both trade entry points with the system actor checks preserved.
pub(crate) fn prepare_trade(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &SystemCommand,
) -> Result<crate::trade::Plan, String> {
    let player = game.players.get(actor).ok_or("unknown actor")?;
    if !player.alive {
        return Err("player eliminated".into());
    }
    match cmd {
        SystemCommand::Trade(command) => crate::trade::prepare(rules, game, actor, command),
        SystemCommand::EstablishTradeRoute { from, to } => {
            let command = crate::trade::legacy_command(game, actor, *from, *to)?;
            crate::trade::prepare(rules, game, actor, &command)
        }
        _ => unreachable!("trade preparation requires a trade command"),
    }
}
pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &SystemCommand,
) -> Result<(), String> {
    let p = game.players.get(actor).ok_or("unknown actor")?;
    if !p.alive {
        return Err("player eliminated".into());
    }
    match cmd {
        SystemCommand::Trade(c) => crate::trade::validate(rules, game, actor, c),
        SystemCommand::Civilization(c) => {
            crate::civilization::complete::validate(rules, game, actor, c)
        }
        SystemCommand::RockBand(c) => crate::rock_bands::validate(rules, game, actor, c),
        SystemCommand::Espionage(c) => crate::espionage::validate(rules, game, actor, c),
        SystemCommand::Congress(c) => crate::congress::validate(rules, game, actor, c),
        SystemCommand::Air(c) => crate::air::validate(rules, game, actor, c),
        SystemCommand::CityEconomy(c) => crate::city_economy::validate(rules, game, actor, c),
        SystemCommand::Tactics(c) => crate::tactics::validate(rules, game, actor, c),
        SystemCommand::Religion(c) => crate::religion::validate(rules, game, actor, c),
        SystemCommand::Culture(c) => crate::culture::validate(rules, game, actor, c),
        SystemCommand::Diplomacy(c) => crate::diplomacy::validate(rules, game, actor, c),
        SystemCommand::Environment(c) => crate::environment::validate(rules, game, actor, c),
        SystemCommand::ResolveCapturedCity { city, disposition } => {
            crate::engine::capture::prepare(rules, game, actor, *city, *disposition).map(|_| ())
        }
        SystemCommand::DeclareWar { target } => crate::diplomacy::validate(
            rules,
            game,
            actor,
            &crate::diplomacy::Command::DeclareWar {
                target: *target,
                casus_belli: crate::diplomacy::CasusBelli::Surprise,
            },
        ),
        SystemCommand::SendEnvoy { city_state } => crate::diplomacy::validate(
            rules,
            game,
            actor,
            &crate::diplomacy::Command::SendEnvoy {
                city_state: *city_state,
            },
        ),
        SystemCommand::SpreadReligion { unit, city } => crate::religion::validate(
            rules,
            game,
            actor,
            &crate::religion::Command::Spread {
                unit: *unit,
                city: *city,
            },
        ),
        SystemCommand::EstablishTradeRoute { from, to } => {
            let command = crate::trade::legacy_command(game, actor, *from, *to)?;
            crate::trade::validate(rules, game, actor, &command)
        }
        SystemCommand::ProposeDeal { .. } | SystemCommand::RespondDeal { .. } => {
            Err("use typed Diplomacy deal decisions".into())
        }
        SystemCommand::FoundReligion { .. } => {
            Err("use Religion::Found with explicit prophet and beliefs".into())
        }
        SystemCommand::RecruitGreatPerson => {
            Err("use Culture with explicit great person choice".into())
        }
        SystemCommand::AppointGovernor { .. } => {
            Err("use Diplomacy with explicit governor kind".into())
        }
        SystemCommand::CongressVote { .. } => {
            Err("use Congress with explicit ballot decisions".into())
        }
    }
}
pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: SystemCommand) -> Vec<String> {
    match cmd {
        SystemCommand::Trade(c) => crate::trade::apply(rules, game, actor, c),
        SystemCommand::Civilization(c) => {
            crate::civilization::complete::apply(rules, game, actor, c)
        }
        SystemCommand::RockBand(c) => crate::rock_bands::apply(rules, game, actor, c),
        SystemCommand::Espionage(c) => crate::espionage::apply(rules, game, actor, c),
        SystemCommand::Congress(c) => crate::congress::apply(rules, game, actor, c),
        SystemCommand::Air(c) => crate::air::apply(rules, game, actor, c),
        SystemCommand::CityEconomy(c) => crate::city_economy::apply(rules, game, actor, c),
        SystemCommand::Tactics(c) => crate::tactics::apply(rules, game, actor, c),
        SystemCommand::Religion(c) => crate::religion::apply(rules, game, actor, c),
        SystemCommand::Culture(c) => crate::culture::apply(rules, game, actor, c),
        SystemCommand::Diplomacy(c) => crate::diplomacy::apply(rules, game, actor, c),
        SystemCommand::Environment(c) => crate::environment::apply(rules, game, actor, c),
        SystemCommand::ResolveCapturedCity { city, disposition } => {
            match crate::engine::capture::prepare(rules, game, actor, city, disposition) {
                Ok(plan) => plan.apply(rules, game),
                Err(error) => vec![error],
            }
        }
        SystemCommand::DeclareWar { target } => crate::diplomacy::apply(
            rules,
            game,
            actor,
            crate::diplomacy::Command::DeclareWar {
                target,
                casus_belli: crate::diplomacy::CasusBelli::Surprise,
            },
        ),
        SystemCommand::SendEnvoy { city_state } => crate::diplomacy::apply(
            rules,
            game,
            actor,
            crate::diplomacy::Command::SendEnvoy { city_state },
        ),
        SystemCommand::SpreadReligion { unit, city } => crate::religion::apply(
            rules,
            game,
            actor,
            crate::religion::Command::Spread { unit, city },
        ),
        SystemCommand::EstablishTradeRoute { from, to } => {
            let command = crate::trade::legacy_command(game, actor, from, to)
                .expect("legacy trade command validated");
            crate::trade::apply(rules, game, actor, command)
        }
        _ => unreachable!("unsupported legacy command cannot pass validation"),
    }
}
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<SystemCommand> {
    if !game.players.contains(actor) {
        return vec![];
    }
    let mut commands = Vec::new();
    for &city in game.systems.pending_captures.keys() {
        for disposition in [
            CaptureDisposition::Keep,
            CaptureDisposition::Raze,
            CaptureDisposition::Liberate,
        ] {
            commands.push(SystemCommand::ResolveCapturedCity { city, disposition });
        }
    }
    commands.extend(
        crate::trade::legal_commands(rules, game, actor)
            .into_iter()
            .map(SystemCommand::Trade),
    );
    commands.extend(
        crate::civilization::complete::legal_commands(rules, game, actor)
            .into_iter()
            .map(SystemCommand::Civilization),
    );
    commands.extend(
        crate::rock_bands::legal_commands(rules, game, actor)
            .into_iter()
            .map(SystemCommand::RockBand),
    );
    commands.extend(
        crate::espionage::legal_commands(rules, game, actor)
            .into_iter()
            .map(SystemCommand::Espionage),
    );
    commands.extend(
        crate::congress::legal_commands(rules, game, actor)
            .into_iter()
            .map(SystemCommand::Congress),
    );
    commands.extend(
        crate::air::legal_commands(rules, game, actor)
            .into_iter()
            .map(SystemCommand::Air),
    );
    commands.extend(
        crate::city_economy::legal_commands(rules, game, actor)
            .into_iter()
            .map(SystemCommand::CityEconomy),
    );
    commands.extend(
        crate::tactics::legal_commands(rules, game, actor)
            .into_iter()
            .map(SystemCommand::Tactics),
    );
    commands.extend(
        crate::religion::legal_commands(rules, game, actor)
            .into_iter()
            .map(SystemCommand::Religion),
    );
    commands.extend(
        crate::culture::legal_commands(rules, game, actor)
            .into_iter()
            .map(SystemCommand::Culture),
    );
    commands.extend(
        crate::diplomacy::legal_commands(rules, game, actor)
            .into_iter()
            .map(SystemCommand::Diplomacy),
    );
    commands.extend(
        crate::environment::legal_commands(rules, game, actor)
            .into_iter()
            .map(SystemCommand::Environment),
    );
    commands.retain(|c| validate(rules, game, actor, c).is_ok());
    commands
}
