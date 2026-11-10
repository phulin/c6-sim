//! Approximate deterministic domain mechanics. All major-player selections are commands.
mod state;
mod upkeep;
mod victory;
use crate::{ids::*, model::*, rules::Ruleset, yields::Yields};
use serde::{Deserialize, Serialize};
pub use state::*;
pub use upkeep::{can_start_project, on_player_turn, on_round, project_completed};
pub use victory::victories;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptureDisposition {
    Keep,
    Raze,
    Liberate,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SystemCommand {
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
pub fn has_open_borders(game: &Game, owner: PlayerId, visitor: PlayerId) -> bool {
    crate::diplomacy::has_open_borders(game, owner, visitor)
}
pub fn suzerain(game: &Game, city_state: PlayerId) -> Option<PlayerId> {
    crate::diplomacy::suzerain(game, city_state)
}

pub fn trade_capacity(rules: &Ruleset, game: &Game, actor: PlayerId) -> usize {
    crate::query::trade_capacity(rules, game, actor)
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
            crate::engine::capture::validate(game, actor, *city, *disposition)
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
            let source = game.cities.get(*from).ok_or("unknown origin")?;
            let target = game.cities.get(*to).ok_or("unknown destination")?;
            let available = p.kind == PlayerKind::Major
                && source.owner == actor
                && from != to
                && crate::congress::trade_allowed(game, actor, target.owner)
                && (target.owner == actor
                    || p.met.contains(&target.owner)
                        && p.known_plots
                            .get(&target.plot)
                            .is_some_and(|v| v.city == Some(*to)))
                && !is_at_war(game, actor, target.owner)
                && game
                    .board
                    .distance(source.plot, target.plot)
                    .is_some_and(|d| d <= 15)
                && game
                    .trade_routes
                    .iter()
                    .filter(|(_, r)| r.owner == actor)
                    .count()
                    < trade_capacity(rules, game, actor)
                && p.units.iter().any(|id| {
                    game.units
                        .get(*id)
                        .is_some_and(|u| u.kind == "trader" && u.plot == source.plot)
                });
            if available {
                Ok(())
            } else {
                Err("trade route prerequisites unmet".into())
            }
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
        SystemCommand::Civilization(c) => {
            return crate::civilization::complete::apply(rules, game, actor, c);
        }
        SystemCommand::RockBand(c) => return crate::rock_bands::apply(rules, game, actor, c),
        SystemCommand::Espionage(c) => return crate::espionage::apply(rules, game, actor, c),
        SystemCommand::Congress(c) => return crate::congress::apply(rules, game, actor, c),
        SystemCommand::Air(c) => return crate::air::apply(rules, game, actor, c),
        SystemCommand::CityEconomy(c) => return crate::city_economy::apply(rules, game, actor, c),
        SystemCommand::Tactics(c) => return crate::tactics::apply(rules, game, actor, c),
        SystemCommand::Religion(c) => return crate::religion::apply(rules, game, actor, c),
        SystemCommand::Culture(c) => return crate::culture::apply(rules, game, actor, c),
        SystemCommand::Diplomacy(c) => return crate::diplomacy::apply(rules, game, actor, c),
        SystemCommand::Environment(c) => return crate::environment::apply(rules, game, actor, c),
        SystemCommand::ResolveCapturedCity { city, disposition } => {
            return crate::engine::capture::apply(rules, game, actor, city, disposition);
        }
        SystemCommand::DeclareWar { target } => {
            return crate::diplomacy::apply(
                rules,
                game,
                actor,
                crate::diplomacy::Command::DeclareWar {
                    target,
                    casus_belli: crate::diplomacy::CasusBelli::Surprise,
                },
            );
        }
        SystemCommand::SendEnvoy { city_state } => {
            return crate::diplomacy::apply(
                rules,
                game,
                actor,
                crate::diplomacy::Command::SendEnvoy { city_state },
            );
        }
        SystemCommand::SpreadReligion { unit, city } => {
            return crate::religion::apply(
                rules,
                game,
                actor,
                crate::religion::Command::Spread { unit, city },
            );
        }
        SystemCommand::EstablishTradeRoute { from, to } => {
            let domestic = game.cities.get(to).unwrap().owner == actor;
            let plot = game.cities.get(from).unwrap().plot;
            let trader = game
                .units
                .iter()
                .find(|(_, u)| u.owner == actor && u.kind == "trader" && u.plot == plot)
                .map(|(id, _)| id)
                .unwrap();
            game.units.remove(trader);
            game.players
                .get_mut(actor)
                .unwrap()
                .units
                .retain(|&id| id != trader);
            game.trade_routes.insert(TradeRoute {
                owner: actor,
                origin: from,
                destination: to,
                remaining_turns: 30,
                yields: crate::civilization::trade_yields(
                    rules,
                    game.players.get(actor).unwrap(),
                    !domestic,
                ) + if domestic {
                    Yields {
                        food: 100,
                        production: 100,
                        ..Yields::ZERO
                    }
                } else {
                    Yields {
                        gold: 300,
                        science: 100,
                        culture: 100,
                        ..Yields::ZERO
                    }
                },
            });
            crate::engine::emit_game_event(
                game,
                crate::engine::GameEvent::TradeEstablished {
                    actor,
                    origin: from,
                    destination: to,
                },
            );
        }
        _ => unreachable!("unsupported legacy command cannot pass validation"),
    }
    vec!["system action completed".into()]
}
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<SystemCommand> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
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
    for &from in &p.cities {
        for (to, _) in game.cities.iter() {
            commands.push(SystemCommand::EstablishTradeRoute { from, to });
        }
    }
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
