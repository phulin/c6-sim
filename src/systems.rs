//! Approximate deterministic domain mechanics. All major-player selections are commands.
mod state;
mod upkeep;
mod victory;
use crate::{ids::*, model::*, rules::Ruleset, yields::Yields};
use serde::{Deserialize, Serialize};
pub use state::*;
pub use upkeep::{can_start_project, on_player_turn, on_round, project_completed};
pub use victory::victories;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SystemCommand {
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

fn district(game: &Game, city: CityId, kind: &str) -> bool {
    game.cities.get(city).is_some_and(|c| {
        c.districts.iter().any(|id| {
            game.districts
                .get(*id)
                .is_some_and(|d| d.kind == kind && !d.pillaged)
        })
    })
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
    if let SystemCommand::Tactics(c) = cmd {
        return crate::tactics::validate(rules, game, actor, c);
    }
    if let SystemCommand::Diplomacy(c) = cmd {
        return crate::diplomacy::validate(rules, game, actor, c);
    }
    if !p.alive || p.kind != PlayerKind::Major {
        return Err("major civilization required".into());
    }
    let own_city = |id| game.cities.get(id).is_some_and(|c| c.owner == actor);
    let contact = |id| {
        game.players
            .get(id)
            .is_some_and(|q| id != actor && q.alive && q.kind != PlayerKind::Barbarian)
            && p.met.contains(&id)
    };
    match cmd {
        SystemCommand::Espionage(c) => return crate::espionage::validate(rules, game, actor, c),
        SystemCommand::Congress(c) => return crate::congress::validate(rules, game, actor, c),
        SystemCommand::CongressVote { .. } => {
            return Err("use Congress with explicit ballot decisions".into());
        }
        SystemCommand::Air(c) => return crate::air::validate(rules, game, actor, c),
        SystemCommand::CityEconomy(c) => {
            return crate::city_economy::validate(rules, game, actor, c);
        }
        SystemCommand::Tactics(c) => return crate::tactics::validate(rules, game, actor, c),
        SystemCommand::Religion(c) => return crate::religion::validate(rules, game, actor, c),
        SystemCommand::Culture(c) => return crate::culture::validate(rules, game, actor, c),
        SystemCommand::Diplomacy(c) => return crate::diplomacy::validate(rules, game, actor, c),
        SystemCommand::Environment(c) => {
            return crate::environment::validate(rules, game, actor, c);
        }
        SystemCommand::DeclareWar { target } => {
            return crate::diplomacy::validate(
                rules,
                game,
                actor,
                &crate::diplomacy::Command::DeclareWar {
                    target: *target,
                    casus_belli: crate::diplomacy::CasusBelli::Surprise,
                },
            );
        }
        SystemCommand::SendEnvoy { city_state } => {
            return crate::diplomacy::validate(
                rules,
                game,
                actor,
                &crate::diplomacy::Command::SendEnvoy {
                    city_state: *city_state,
                },
            );
        }
        SystemCommand::SpreadReligion { unit, city } => {
            return crate::religion::validate(
                rules,
                game,
                actor,
                &crate::religion::Command::Spread {
                    unit: *unit,
                    city: *city,
                },
            );
        }
        SystemCommand::FoundReligion { .. } => {
            return Err("use Religion::Found with explicit prophet and beliefs".into());
        }
        SystemCommand::RecruitGreatPerson => {
            return Err("use Culture with explicit great person choice".into());
        }
        SystemCommand::AppointGovernor { .. } => {
            return Err("use Diplomacy with explicit governor kind".into());
        }
        SystemCommand::ProposeDeal { .. } | SystemCommand::RespondDeal { .. } => {
            return Err("use typed Diplomacy deal proposal/response".into());
        }
        _ => {}
    }
    let valid = match cmd {
        SystemCommand::Espionage(_)
        | SystemCommand::Congress(_)
        | SystemCommand::Air(_)
        | SystemCommand::CityEconomy(_)
        | SystemCommand::Tactics(_)
        | SystemCommand::Religion(_)
        | SystemCommand::Culture(_)
        | SystemCommand::Diplomacy(_)
        | SystemCommand::Environment(_) => unreachable!(),
        SystemCommand::EstablishTradeRoute { from, to } => {
            own_city(*from)
                && game
                    .cities
                    .get(*to)
                    .is_some_and(|c| crate::congress::trade_allowed(game, actor, c.owner))
                && from != to
                && game.cities.get(*to).is_some_and(|c| {
                    (c.owner == actor || contact(c.owner))
                        && (c.owner == actor
                            || p.known_plots
                                .get(&c.plot)
                                .is_some_and(|plot| plot.city == Some(*to)))
                        && !is_at_war(game, actor, c.owner)
                        && game
                            .cities
                            .get(*from)
                            .and_then(|f| game.board.distance(f.plot, c.plot))
                            .is_some_and(|d| d <= 15)
                })
                && game
                    .trade_routes
                    .iter()
                    .filter(|(_, r)| r.owner == actor)
                    .count()
                    < trade_capacity(rules, game, actor)
                && p.units.iter().any(|id| {
                    game.units.get(*id).is_some_and(|u| {
                        u.kind == "trader"
                            && game.cities.get(*from).is_some_and(|c| u.plot == c.plot)
                    })
                })
        }
        SystemCommand::DeclareWar { target } => {
            contact(*target)
                && !is_at_war(game, actor, *target)
                && game
                    .diplomacy
                    .relation(actor, *target)
                    .is_none_or(|r| !r.friendship && !r.alliance && r.peace_until <= game.turn)
        }
        SystemCommand::ProposeDeal {
            target,
            gold,
            open_borders,
            peace,
        } => {
            contact(*target)
                && game
                    .players
                    .get(*target)
                    .is_some_and(|q| q.kind == PlayerKind::Major)
                && *gold >= 0
                && p.gold >= *gold
                && (*gold > 0 || *open_borders || *peace)
                && (*peace == is_at_war(game, actor, *target))
                && !game.systems.proposals.iter().any(|d| {
                    !d.resolved
                        && d.expires >= game.turn
                        && d.proposer == actor
                        && d.target == *target
                })
        }
        SystemCommand::RespondDeal { deal, accept } => {
            game.systems.proposals.get(*deal as usize).is_some_and(|d| {
                d.target == actor
                    && !d.resolved
                    && d.expires >= game.turn
                    && game
                        .players
                        .get(d.proposer)
                        .is_some_and(|q| q.alive && (!*accept || q.gold >= d.gold))
            })
        }
        SystemCommand::SendEnvoy { city_state } => {
            p.unassigned_envoys > 0
                && contact(*city_state)
                && game
                    .players
                    .get(*city_state)
                    .is_some_and(|q| q.kind == PlayerKind::CityState)
                && !is_at_war(game, actor, *city_state)
        }
        SystemCommand::FoundReligion { city, name } => {
            own_city(*city)
                && p.religion.is_none()
                && district(game, *city, "holy_site")
                && p.faith >= 20_000
                && !name.trim().is_empty()
                && name.len() <= 80
                && game.world.religions.len()
                    < game
                        .players
                        .iter()
                        .filter(|(_, q)| q.kind == PlayerKind::Major)
                        .count()
                        .div_ceil(2)
                        .max(1)
                && !game.world.religions.iter().any(|(_, r)| r.name == *name)
        }
        SystemCommand::SpreadReligion { unit, city } => game.units.get(*unit).is_some_and(|u| {
            u.owner == actor
                && (u.kind == "missionary" || u.kind == "apostle")
                && u.charges > 0
                && u.movement > 0
                && u.religion.or(p.religion).is_some()
                && game.cities.get(*city).is_some_and(|c| {
                    p.visible.contains(&c.plot)
                        && game.board.distance(u.plot, c.plot).is_some_and(|d| d <= 1)
                })
        }),
        SystemCommand::RecruitGreatPerson => p.great_people_points.values().sum::<i32>() >= 10_000,
        SystemCommand::AppointGovernor { city } => {
            own_city(*city)
                && p.governor_titles > 0
                && game.cities.get(*city).is_some_and(|c| c.governor.is_none())
        }
        SystemCommand::CongressVote { candidate, votes } => {
            game.world
                .congress
                .as_ref()
                .is_some_and(|c| c.deadline_turn >= game.turn)
                && game
                    .players
                    .get(*candidate)
                    .is_some_and(|q| q.alive && q.kind == PlayerKind::Major)
                && *votes > 0
                && *votes <= 20
                && p.diplomatic_favor >= vote_cost(*votes)
                && !game.systems.congress_votes.contains_key(&actor)
        }
    };
    if valid {
        Ok(())
    } else {
        Err("system command prerequisites unmet".into())
    }
}
fn vote_cost(votes: u32) -> i32 {
    (votes.saturating_mul(votes.saturating_sub(1)) * 5) as i32
}
pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: SystemCommand) -> Vec<String> {
    match cmd {
        SystemCommand::Espionage(c) => return crate::espionage::apply(rules, game, actor, c),
        SystemCommand::Congress(c) => return crate::congress::apply(rules, game, actor, c),
        SystemCommand::Air(c) => return crate::air::apply(rules, game, actor, c),
        SystemCommand::CityEconomy(c) => return crate::city_economy::apply(rules, game, actor, c),
        SystemCommand::Tactics(c) => return crate::tactics::apply(rules, game, actor, c),
        SystemCommand::Religion(c) => return crate::religion::apply(rules, game, actor, c),
        SystemCommand::Culture(c) => return crate::culture::apply(rules, game, actor, c),
        SystemCommand::Diplomacy(c) => return crate::diplomacy::apply(rules, game, actor, c),
        SystemCommand::Environment(c) => return crate::environment::apply(rules, game, actor, c),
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
        SystemCommand::ProposeDeal {
            target,
            gold,
            open_borders,
            peace,
        } => game.systems.proposals.push(Proposal {
            proposer: actor,
            target,
            gold,
            open_borders,
            peace,
            expires: game.turn + 10,
            resolved: false,
        }),
        SystemCommand::RespondDeal { deal, accept } => {
            let d = game.systems.proposals[deal as usize].clone();
            game.systems.proposals[deal as usize].resolved = true;
            if accept {
                game.players.get_mut(d.proposer).unwrap().gold -= d.gold;
                game.players.get_mut(actor).unwrap().gold += d.gold;
                let r = game.diplomacy.relation_mut(actor, d.proposer);
                if d.peace {
                    r.at_war = false;
                    r.peace_until = game.turn + 10;
                }
                if d.open_borders {
                    r.open_borders = true;
                    game.systems
                        .border_expiry
                        .insert(Diplomacy::key(actor, d.proposer), game.turn + 30);
                }
            }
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
        }
        SystemCommand::FoundReligion { city, name } => {
            let id = game.world.religions.insert(Religion {
                founder: actor,
                name,
                holy_city: Some(city),
                ..Religion::default()
            });
            let p = game.players.get_mut(actor).unwrap();
            p.religion = Some(id);
            p.faith -= 20_000;
            let c = game.cities.get_mut(city).unwrap();
            c.religious_pressure.insert(id, 1000);
            recompute_followers(c);
        }
        SystemCommand::RecruitGreatPerson => {
            let p = game.players.get_mut(actor).unwrap();
            let mut remaining = 10_000;
            for v in p.great_people_points.values_mut() {
                let used = remaining.min(*v);
                *v -= used;
                remaining -= used;
            }
            p.science_progress += 2000;
            p.culture_progress += 2000;
            p.tourism += 200;
            game.systems.players.entry(actor).or_default().great_people += 1;
        }
        SystemCommand::AppointGovernor { city } => {
            let p = game.players.get_mut(actor).unwrap();
            p.governor_titles -= 1;
            p.governors.push(Governor {
                kind: "steward".into(),
                city: Some(city),
                established_turn: game.turn + 5,
                ..Governor::default()
            });
            game.cities.get_mut(city).unwrap().governor = Some("steward".into());
            game.systems
                .governor_established
                .insert(city, game.turn + 5);
        }
        SystemCommand::CongressVote { candidate, votes } => {
            game.players.get_mut(actor).unwrap().diplomatic_favor -= vote_cost(votes);
            game.systems
                .congress_votes
                .insert(actor, (candidate, votes));
        }
    }
    vec!["system action completed".into()]
}
pub(crate) fn recompute_followers(city: &mut City) {
    // Include an irreligious bucket and apportion population by largest remainder.
    // This permits a one-population holy city to actually follow its religion.
    let total = city
        .religious_pressure
        .values()
        .map(|&n| i64::from(n.max(0)))
        .sum::<i64>()
        + 100;
    let mut buckets: Vec<_> = city
        .religious_pressure
        .iter()
        .map(|(&r, &n)| {
            let scaled = i64::from(n.max(0)) * i64::from(city.population);
            (Some(r), (scaled / total) as u32, scaled % total)
        })
        .collect();
    let secular = 100 * i64::from(city.population);
    buckets.push((None, (secular / total) as u32, secular % total));
    let assigned: u32 = buckets.iter().map(|b| b.1).sum();
    buckets.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    for bucket in buckets
        .iter_mut()
        .take((city.population - assigned) as usize)
    {
        bucket.1 += 1;
    }
    city.religion_followers = buckets
        .into_iter()
        .filter_map(|(r, n, _)| r.map(|r| (r, n)))
        .collect();
}
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<SystemCommand> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    let mut commands = vec![SystemCommand::RecruitGreatPerson];
    for &city in &p.cities {
        commands.push(SystemCommand::FoundReligion {
            city,
            name: format!("Faith of {}", p.name),
        });
        commands.push(SystemCommand::AppointGovernor { city });
        for (to, _) in game.cities.iter() {
            commands.push(SystemCommand::EstablishTradeRoute { from: city, to });
        }
    }
    for &unit in &p.units {
        if game
            .units
            .get(unit)
            .is_some_and(|u| u.kind == "missionary" || u.kind == "apostle")
        {
            for (city, _) in game.cities.iter() {
                commands.push(SystemCommand::SpreadReligion { unit, city });
            }
        }
    }
    for (target, q) in game.players.iter() {
        commands.push(SystemCommand::DeclareWar { target });
        commands.push(SystemCommand::SendEnvoy { city_state: target });
        if q.kind == PlayerKind::Major {
            commands.push(SystemCommand::ProposeDeal {
                target,
                gold: 0,
                open_borders: !is_at_war(game, actor, target),
                peace: is_at_war(game, actor, target),
            });
            for votes in [1, 2, 3, 5] {
                commands.push(SystemCommand::CongressVote {
                    candidate: target,
                    votes,
                });
            }
        }
    }
    for (i, d) in game.systems.proposals.iter().enumerate() {
        if d.target == actor && !d.resolved {
            commands.push(SystemCommand::RespondDeal {
                deal: i as u32,
                accept: true,
            });
            commands.push(SystemCommand::RespondDeal {
                deal: i as u32,
                accept: false,
            });
        }
    }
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
