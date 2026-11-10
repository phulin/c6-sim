use super::*;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmergencyKind {
    Aid {
        victim: PlayerId,
    },
    Military {
        victim: PlayerId,
        aggressor: PlayerId,
        city: CityId,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Opportunity {
    pub kind: EmergencyKind,
    pub expires: u32,
    pub proposed: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EmergencyBallot {
    pub approve: bool,
    pub votes: u32,
    pub cost: i32,
    pub favor_before: i32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Competition {
    #[serde(default)]
    pub ballots: BTreeMap<PlayerId, EmergencyBallot>,
    pub kind: EmergencyKind,
    pub invited: Vec<PlayerId>,
    pub responses: BTreeMap<PlayerId, bool>,
    pub scores: BTreeMap<PlayerId, i64>,
    pub deadline: u32,
    pub started: bool,
    pub resolved: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmergencyCommand {
    Vote {
        competition: usize,
        approve: bool,
        votes: u32,
    },
    Propose {
        opportunity: usize,
    },
    Respond {
        competition: usize,
        join: bool,
    },
    SendAid {
        competition: usize,
        gold: i32,
    },
}
/// Record a gameplay disaster affecting a victim; proposing relief remains a policy choice.
pub fn disaster(game: &mut Game, victim: PlayerId) {
    if majors(game).contains(&victim) {
        game.systems.congress.opportunities.push(Opportunity {
            kind: EmergencyKind::Aid { victim },
            expires: game.turn.saturating_add(10),
            proposed: false,
        });
    }
}
/// Capture hook. Eligibility is approximate: a victim may propose within ten rounds.
pub fn city_captured(game: &mut Game, city: CityId, victim: PlayerId, aggressor: PlayerId) {
    if victim != aggressor && majors(game).contains(&victim) && majors(game).contains(&aggressor) {
        game.systems.congress.opportunities.push(Opportunity {
            kind: EmergencyKind::Military {
                victim,
                aggressor,
                city,
            },
            expires: game.turn.saturating_add(10),
            proposed: false,
        });
    }
}
fn victim(kind: &EmergencyKind) -> PlayerId {
    match kind {
        EmergencyKind::Aid { victim } | EmergencyKind::Military { victim, .. } => *victim,
    }
}
pub(super) fn emergency_pending(game: &Game, actor: PlayerId) -> Option<String> {
    game.systems
        .congress
        .competitions
        .iter()
        .any(|c| {
            !c.resolved
                && !c.started
                && c.invited.contains(&actor)
                && !c.responses.contains_key(&actor)
        })
        .then(|| "Congress emergency invitation: explicitly join or decline".into())
}
pub(super) fn validate_emergency(
    game: &Game,
    actor: PlayerId,
    cmd: &EmergencyCommand,
) -> Result<(), String> {
    match cmd {
        EmergencyCommand::Vote {
            competition, votes, ..
        } => {
            validate_emergency(
                game,
                actor,
                &EmergencyCommand::Respond {
                    competition: *competition,
                    join: false,
                },
            )?;
            if *votes == 0
                || vote_cost(*votes)
                    > i64::from(
                        game.players
                            .get(actor)
                            .map_or(0, |p| p.diplomatic_favor.max(0)),
                    )
            {
                return Err("invalid or unaffordable special-session votes".into());
            }
        }
        EmergencyCommand::Propose { opportunity } => {
            let o = game
                .systems
                .congress
                .opportunities
                .get(*opportunity)
                .ok_or("unknown emergency opportunity")?;
            if o.proposed
                || o.expires < game.turn
                || victim(&o.kind) != actor
                || game
                    .players
                    .get(actor)
                    .is_none_or(|p| p.diplomatic_favor < 30)
            {
                return Err("emergency proposal unavailable or insufficient favor".into());
            }
        }
        EmergencyCommand::Respond { competition, .. } => {
            let c = game
                .systems
                .congress
                .competitions
                .get(*competition)
                .ok_or("unknown competition")?;
            if c.resolved
                || c.started
                || !c.invited.contains(&actor)
                || c.responses.contains_key(&actor)
            {
                return Err("invitation unavailable".into());
            }
        }
        EmergencyCommand::SendAid { competition, gold } => {
            let c = game
                .systems
                .congress
                .competitions
                .get(*competition)
                .ok_or("unknown competition")?;
            if !matches!(c.kind, EmergencyKind::Aid { .. })
                || c.resolved
                || !c.started
                || c.deadline <= game.turn
                || c.responses.get(&actor) != Some(&true)
                || *gold <= 0
                || game.players.get(actor).is_none_or(|p| p.gold < *gold)
                || game
                    .players
                    .get(victim(&c.kind))
                    .is_none_or(|p| p.gold.checked_add(*gold).is_none())
            {
                return Err("aid contribution unavailable or unaffordable".into());
            }
        }
    }
    Ok(())
}
pub(super) fn apply_emergency(
    game: &mut Game,
    actor: PlayerId,
    cmd: EmergencyCommand,
) -> Vec<String> {
    match cmd {
        EmergencyCommand::Vote {
            competition,
            approve,
            votes,
        } => {
            let player = game.players.get_mut(actor).unwrap();
            let favor_before = player.diplomatic_favor;
            let cost = vote_cost(votes) as i32;
            player.diplomatic_favor -= cost;
            let c = &mut game.systems.congress.competitions[competition];
            c.responses.insert(actor, approve);
            c.ballots.insert(
                actor,
                EmergencyBallot {
                    approve,
                    votes,
                    cost,
                    favor_before,
                },
            );
        }
        EmergencyCommand::Propose { opportunity } => {
            game.players.get_mut(actor).unwrap().diplomatic_favor -= 30;
            let o = &mut game.systems.congress.opportunities[opportunity];
            o.proposed = true;
            let kind = o.kind.clone();
            let invited = majors(game)
                .into_iter()
                .filter(|id| {
                    *id != actor
                        && game
                            .players
                            .get(*id)
                            .is_some_and(|p| p.met.contains(&actor))
                        && !matches!(kind,EmergencyKind::Military{aggressor,..} if *id==aggressor)
                })
                .collect();
            game.systems.congress.competitions.push(Competition {
                kind,
                ballots: BTreeMap::new(),
                invited,
                responses: BTreeMap::new(),
                scores: BTreeMap::new(),
                deadline: game.turn.saturating_add(30),
                started: false,
                resolved: false,
            });
        }
        EmergencyCommand::Respond { competition, join } => {
            let favor_before = game.players.get(actor).unwrap().diplomatic_favor;
            let c = &mut game.systems.congress.competitions[competition];
            c.responses.insert(actor, join);
            c.ballots.insert(
                actor,
                EmergencyBallot {
                    approve: join,
                    votes: 1,
                    cost: 0,
                    favor_before,
                },
            );
        }
        EmergencyCommand::SendAid { competition, gold } => {
            let c = &mut game.systems.congress.competitions[competition];
            let recipient = victim(&c.kind);
            *c.scores.entry(actor).or_default() += i64::from(gold);
            game.players.get_mut(actor).unwrap().gold -= gold;
            game.players.get_mut(recipient).unwrap().gold = game
                .players
                .get(recipient)
                .unwrap()
                .gold
                .saturating_add(gold);
        }
    }
    let mut e = vec!["Congress emergency decision recorded".into()];
    e.extend(emergency_round(game));
    e
}
pub(super) fn emergency_round(game: &mut Game) -> Vec<String> {
    let mut events = vec![];
    for i in 0..game.systems.congress.competitions.len() {
        let c = &game.systems.congress.competitions[i];
        if c.resolved {
            continue;
        }
        if !c.started {
            if !c
                .invited
                .iter()
                .filter(|p| game.players.get(**p).is_some_and(|p| p.alive))
                .all(|p| c.responses.contains_key(p))
            {
                continue;
            }
            let total = |approve| {
                c.responses
                    .iter()
                    .filter(|(_, b)| **b == approve)
                    .map(|(id, _)| u64::from(c.ballots.get(id).map_or(1, |b| b.votes)))
                    .sum::<u64>()
            };
            let (yes, no) = (total(true), total(false));
            let best = c.ballots.iter().max_by(|(a, b), (d, e)| {
                (i64::from(b.cost) * i64::from(e.favor_before.max(1)))
                    .cmp(&(i64::from(e.cost) * i64::from(b.favor_before.max(1))))
                    .then_with(|| d.cmp(a))
            });
            let passed =
                yes > no || (yes == no && best.is_some_and(|(_, b)| b.cost > 0 && b.approve));
            let refunds: Vec<_> = c
                .ballots
                .iter()
                .filter(|(_, b)| b.approve != passed)
                .map(|(id, b)| (*id, b.cost))
                .collect();
            for (id, cost) in refunds {
                if let Some(p) = game.players.get_mut(id) {
                    p.diplomatic_favor = p.diplomatic_favor.saturating_add(cost);
                }
            }
            if !passed {
                game.systems.congress.competitions[i].resolved = true;
                events.push("Emergency proposal rejected".into());
                continue;
            }
            let c = &mut game.systems.congress.competitions[i];
            c.started = true;
            c.deadline = game.turn.saturating_add(30);
            if let EmergencyKind::Military { aggressor, .. } = c.kind {
                for (&id, &join) in &c.responses {
                    if join {
                        game.diplomacy.relation_mut(id, aggressor).at_war = true;
                    }
                }
            }
            events.push("Emergency competition started".into());
        }
        let c = &game.systems.congress.competitions[i];
        let liberated = match c.kind {
            EmergencyKind::Military { victim, city, .. } => {
                game.cities.get(city).is_some_and(|c| c.owner == victim)
            }
            _ => false,
        };
        if !liberated && game.turn < c.deadline {
            continue;
        }
        let c = &mut game.systems.congress.competitions[i];
        c.resolved = true;
        match c.kind {
            EmergencyKind::Aid { .. } => {
                let mut ranked: Vec<_> = c
                    .scores
                    .iter()
                    .filter(|(_, s)| **s > 0)
                    .map(|(&p, &s)| (p, s))
                    .collect();
                ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                for (rank, (id, _)) in ranked.iter().enumerate() {
                    let p = game.players.get_mut(*id).unwrap();
                    if rank == 0 {
                        p.diplomatic_victory_points = p.diplomatic_victory_points.saturating_add(2);
                    } else if rank < ranked.len().div_ceil(4) {
                        p.diplomatic_favor = p.diplomatic_favor.saturating_add(100);
                    } else if rank < ranked.len().div_ceil(2) {
                        p.diplomatic_favor = p.diplomatic_favor.saturating_add(50);
                    }
                }
            }
            EmergencyKind::Military { aggressor, .. } => {
                if liberated {
                    for (&id, &join) in &c.responses {
                        if join {
                            let p = game.players.get_mut(id).unwrap();
                            p.diplomatic_favor = p.diplomatic_favor.saturating_add(100);
                        }
                    }
                } else if let Some(p) = game.players.get_mut(aggressor) {
                    p.diplomatic_favor = p.diplomatic_favor.saturating_add(100);
                }
            }
        }
        events.push("Emergency competition completed".into());
    }
    events
}
pub(super) fn legal_emergency(game: &Game, actor: PlayerId) -> Vec<EmergencyCommand> {
    let mut out = vec![];
    for (i, _) in game.systems.congress.opportunities.iter().enumerate() {
        out.push(EmergencyCommand::Propose { opportunity: i });
    }
    for (i, _) in game.systems.congress.competitions.iter().enumerate() {
        for join in [false, true] {
            out.push(EmergencyCommand::Respond {
                competition: i,
                join,
            });
        }
        for gold in [100, 1000, 10000] {
            out.push(EmergencyCommand::SendAid {
                competition: i,
                gold,
            });
        }
    }
    out.retain(|c| validate_emergency(game, actor, c).is_ok());
    out
}
pub(super) fn validate_emergency_state(game: &Game) -> Result<(), String> {
    for c in &game.systems.congress.competitions {
        if c.ballots.iter().any(|(id, b)| {
            c.responses.get(id) != Some(&b.approve)
                || b.votes == 0
                || vote_cost(b.votes) != i64::from(b.cost)
                || b.favor_before < b.cost
        }) || !game.players.contains(victim(&c.kind))
            || c.responses.keys().any(|id| !c.invited.contains(id))
            || c.scores
                .iter()
                .any(|(id, s)| *s < 0 || c.responses.get(id) != Some(&true))
        {
            return Err("invalid emergency state".into());
        }
    }
    Ok(())
}
