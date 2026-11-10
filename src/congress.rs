//! Approximate Gathering Storm Congress. See docs/congress.md for public sources and limits.
use crate::{ids::*, model::*, rules::Ruleset, yields::Yields};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
mod choices;
pub use choices::*;
mod effects;
mod emergency;
pub use effects::*;
pub use emergency::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Resolution {
    MilitaryAdvisory,
    UrbanDevelopment,
    MercenaryCompanies,
    Patronage,
    TradePolicy,
    LuxuryPolicy,
    PublicWorks,
    DiplomaticVictory,
    PolicyTreaty,
}
pub const ROSTER: &[Resolution] = &[
    Resolution::MilitaryAdvisory,
    Resolution::UrbanDevelopment,
    Resolution::MercenaryCompanies,
    Resolution::Patronage,
    Resolution::TradePolicy,
    Resolution::LuxuryPolicy,
    Resolution::PublicWorks,
    Resolution::PolicyTreaty,
];
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Side {
    A,
    B,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Target {
    Player(PlayerId),
    UnitClass(String),
    District(String),
    Currency(String),
    GreatPersonClass(String),
    Resource(String),
    Project(String),
    Policy(String),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ballot {
    pub side: Side,
    pub target: Target,
    pub votes: u32,
    pub cost: i32,
    pub favor_before: i32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agenda {
    pub resolution: Resolution,
    pub ballots: BTreeMap<PlayerId, Option<Ballot>>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub opened: u32,
    pub participants: Vec<PlayerId>,
    pub agenda: Vec<Agenda>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enactment {
    pub resolution: Resolution,
    pub side: Side,
    pub target: Target,
    pub expires: u32,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub session: Option<Session>,
    pub active: Vec<Enactment>,
    pub history: Vec<Enactment>,
    pub last_session: u32,
    pub opportunities: Vec<Opportunity>,
    pub competitions: Vec<Competition>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Vote {
        agenda: usize,
        side: Side,
        target: Target,
        votes: u32,
    },
    Abstain {
        agenda: usize,
    },
    Emergency(EmergencyCommand),
}
/// Full lazy ballot space: choose either side, any listed target, and 1..=max_votes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BallotOptions {
    pub agenda: usize,
    pub resolution: Resolution,
    pub targets: Vec<Target>,
    pub max_votes: u32,
}
pub fn vote_cost(votes: u32) -> i64 {
    i64::from(votes)
        .saturating_mul(i64::from(votes.saturating_sub(1)))
        .saturating_mul(5)
}
fn majors(game: &Game) -> Vec<PlayerId> {
    game.players
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        .map(|(id, _)| id)
        .collect()
}
pub fn targets(rules: &Ruleset, game: &Game, resolution: Resolution) -> Vec<Target> {
    match resolution {
        Resolution::DiplomaticVictory | Resolution::TradePolicy => {
            majors(game).into_iter().map(Target::Player).collect()
        }
        Resolution::MilitaryAdvisory => [
            "melee",
            "ranged",
            "anti_cavalry",
            "light_cavalry",
            "heavy_cavalry",
            "siege",
            "recon",
            "naval_melee",
            "naval_ranged",
            "naval_raider",
            "air_fighter",
            "air_bomber",
        ]
        .into_iter()
        .map(|s| Target::UnitClass(s.into()))
        .collect(),
        Resolution::UrbanDevelopment => rules
            .districts
            .keys()
            .cloned()
            .map(Target::District)
            .collect(),
        Resolution::MercenaryCompanies => ["production", "gold", "faith"]
            .into_iter()
            .map(|s| Target::Currency(s.into()))
            .collect(),
        Resolution::Patronage => [
            "general",
            "admiral",
            "engineer",
            "merchant",
            "scientist",
            "writer",
            "artist",
            "musician",
            "prophet",
        ]
        .into_iter()
        .map(|s| Target::GreatPersonClass(s.into()))
        .collect(),
        Resolution::LuxuryPolicy => rules
            .resources
            .iter()
            .filter(|(_, r)| r.class == crate::rules::ResourceClass::Luxury)
            .map(|(k, _)| Target::Resource(k.clone()))
            .collect(),
        Resolution::PolicyTreaty => rules.policies.keys().cloned().map(Target::Policy).collect(),
        Resolution::PublicWorks => rules
            .projects
            .keys()
            .cloned()
            .map(Target::Project)
            .collect(),
    }
}
pub fn ballot_options(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<BallotOptions> {
    let Some(s) = &game.systems.congress.session else {
        return vec![];
    };
    if !s.participants.contains(&actor) {
        return vec![];
    }
    let favor = game
        .players
        .get(actor)
        .map_or(0, |p| p.diplomatic_favor.max(0));
    let mut max = 1;
    while vote_cost(max + 1) <= i64::from(favor) {
        max += 1;
    }
    s.agenda
        .iter()
        .enumerate()
        .filter(|(_, a)| !a.ballots.contains_key(&actor))
        .map(|(i, a)| BallotOptions {
            agenda: i,
            resolution: a.resolution,
            targets: targets(rules, game, a.resolution),
            max_votes: max,
        })
        .collect()
}
pub fn pending_decision(game: &Game, actor: PlayerId) -> Option<String> {
    if let Some(s) = game.systems.congress.session.as_ref()
        && s.participants.contains(&actor)
        && s.agenda.iter().any(|a| !a.ballots.contains_key(&actor))
    {
        return Some("World Congress ballot: vote with explicit option/target or abstain".into());
    }
    emergency_pending(game, actor)
}
pub fn is_required(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::Vote { .. }
            | Command::Abstain { .. }
            | Command::Emergency(EmergencyCommand::Respond { .. } | EmergencyCommand::Vote { .. })
    )
}
pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    if !majors(game).contains(&actor) {
        return Err("living major required".into());
    }
    if let Command::Emergency(c) = cmd {
        return validate_emergency(game, actor, c);
    }
    let i = match cmd {
        Command::Emergency(_) => unreachable!(),
        Command::Vote { agenda, .. } | Command::Abstain { agenda } => *agenda,
    };
    let option = ballot_options(rules, game, actor)
        .into_iter()
        .find(|o| o.agenda == i)
        .ok_or("no unanswered ballot")?;
    if let Command::Vote { target, votes, .. } = cmd
        && (*votes == 0 || *votes > option.max_votes || !option.targets.contains(target))
    {
        return Err("invalid target or unaffordable vote count".into());
    }
    Ok(())
}
pub fn apply(_rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    if let Command::Emergency(c) = cmd {
        return apply_emergency(game, actor, c);
    }
    let (i, ballot) = match cmd {
        Command::Emergency(_) => unreachable!(),
        Command::Abstain { agenda } => (agenda, None),
        Command::Vote {
            agenda,
            side,
            target,
            votes,
        } => {
            let p = game.players.get_mut(actor).unwrap();
            let before = p.diplomatic_favor;
            let cost = vote_cost(votes) as i32;
            p.diplomatic_favor -= cost;
            (
                agenda,
                Some(Ballot {
                    side,
                    target,
                    votes,
                    cost,
                    favor_before: before,
                }),
            )
        }
    };
    game.systems.congress.session.as_mut().unwrap().agenda[i]
        .ballots
        .insert(actor, ballot);
    if session_complete(game) {
        resolve(game)
    } else {
        vec!["Congress ballot recorded".into()]
    }
}
fn session_complete(game: &Game) -> bool {
    game.systems.congress.session.as_ref().is_some_and(|s| {
        s.participants
            .iter()
            .filter(|p| game.players.get(**p).is_some_and(|p| p.alive))
            .all(|p| s.agenda.iter().all(|a| a.ballots.contains_key(p)))
    })
}
fn resolve(game: &mut Game) -> Vec<String> {
    let s = game.systems.congress.session.take().unwrap();
    let mut events = vec![];
    for a in s.agenda {
        let ballots: Vec<_> = a
            .ballots
            .iter()
            .filter_map(|(p, b)| b.as_ref().map(|b| (*p, b)))
            .collect();
        if ballots.is_empty() {
            continue;
        }
        // Percentage of available favor breaks ties; remaining ties use stable player IDs.
        let priority = |b: &Ballot, c: &Ballot| {
            (i64::from(b.cost) * i64::from(c.favor_before.max(1)))
                .cmp(&(i64::from(c.cost) * i64::from(b.favor_before.max(1))))
        };
        let best = ballots
            .iter()
            .max_by(|(p, b), (q, c)| priority(b, c).then_with(|| q.cmp(p)))
            .unwrap()
            .1;
        let sum = |side| {
            ballots
                .iter()
                .filter(|(_, b)| b.side == side)
                .map(|(_, b)| u64::from(b.votes))
                .sum::<u64>()
        };
        let side = match sum(Side::A).cmp(&sum(Side::B)) {
            std::cmp::Ordering::Greater => Side::A,
            std::cmp::Ordering::Less => Side::B,
            _ => best.side,
        };
        let mut totals: BTreeMap<Target, u64> = BTreeMap::new();
        for (_, b) in &ballots {
            if b.side == side {
                *totals.entry(b.target.clone()).or_default() += u64::from(b.votes);
            }
        }
        let target = totals
            .into_iter()
            .max_by(|(t, n), (u, m)| {
                n.cmp(m).then_with(|| {
                    let tb = ballots
                        .iter()
                        .filter(|(_, b)| b.side == side && b.target == *t)
                        .max_by(|(p, b), (q, c)| priority(b, c).then_with(|| q.cmp(p)))
                        .unwrap();
                    let ub = ballots
                        .iter()
                        .filter(|(_, b)| b.side == side && b.target == *u)
                        .max_by(|(p, b), (q, c)| priority(b, c).then_with(|| q.cmp(p)))
                        .unwrap();
                    priority(tb.1, ub.1).then_with(|| ub.0.cmp(&tb.0))
                })
            })
            .unwrap()
            .0;
        if a.resolution == Resolution::DiplomaticVictory
            && let Target::Player(id) = target
        {
            let p = game.players.get_mut(id).unwrap();
            p.diplomatic_victory_points = if side == Side::A {
                p.diplomatic_victory_points.saturating_add(2)
            } else {
                p.diplomatic_victory_points.saturating_sub(2)
            };
        }
        for (id, b) in ballots {
            let refund = if b.side != side {
                b.cost
            } else if b.target != target {
                b.cost / 2
            } else {
                0
            };
            let player = game.players.get_mut(id).unwrap();
            player.diplomatic_favor = player.diplomatic_favor.saturating_add(refund);
            if b.side == side && b.target == target {
                let p = game.players.get_mut(id).unwrap();
                p.diplomatic_victory_points = p.diplomatic_victory_points.saturating_add(1);
            }
        }
        let e = Enactment {
            resolution: a.resolution,
            side,
            target,
            expires: game.turn.saturating_add(30),
        };
        events.push(format!(
            "Congress enacted {:?} {:?} {:?}",
            e.resolution, e.side, e.target
        ));
        if e.resolution != Resolution::DiplomaticVictory {
            if e.resolution == Resolution::TradePolicy && e.side == Side::B {
                let remove: Vec<_> = game
                    .trade_routes
                    .iter()
                    .filter(|(_, r)| {
                        game.cities
                            .get(r.origin)
                            .zip(game.cities.get(r.destination))
                            .is_some_and(|(a, b)| {
                                a.owner != b.owner
                                    && (e.target == Target::Player(a.owner)
                                        || e.target == Target::Player(b.owner))
                            })
                    })
                    .map(|(id, _)| id)
                    .collect();
                for id in remove {
                    game.trade_routes.remove(id);
                }
            }
            game.systems
                .congress
                .active
                .retain(|old| old.resolution != e.resolution);
            game.systems.congress.active.push(e.clone());
        }
        game.systems.congress.history.push(e);
    }
    events
}
pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    game.systems
        .congress
        .active
        .retain(|e| e.expires > game.turn);
    let mut events = emergency_round(game);
    if session_complete(game) {
        events.extend(resolve(game));
    }
    if game.systems.congress.session.is_none()
        && game.turn >= game.systems.congress.last_session.saturating_add(30)
        && game
            .players
            .iter()
            .any(|(_, p)| p.alive && p.kind == PlayerKind::Major && p.era >= Era::Medieval)
    {
        let mut roster: Vec<_> = ROSTER
            .iter()
            .copied()
            .filter(|r| !targets(rules, game, *r).is_empty())
            .collect();
        let mut agenda = vec![];
        for _ in 0..2.min(roster.len()) {
            let i = game.rng.gameplay.below(roster.len() as u32).unwrap() as usize;
            agenda.push(Agenda {
                resolution: roster.remove(i),
                ballots: BTreeMap::new(),
            });
        }
        if game
            .players
            .iter()
            .any(|(_, p)| p.alive && p.kind == PlayerKind::Major && p.era >= Era::Modern)
        {
            agenda.push(Agenda {
                resolution: Resolution::DiplomaticVictory,
                ballots: BTreeMap::new(),
            });
        }
        game.systems.congress.last_session = game.turn;
        game.systems.congress.session = Some(Session {
            opened: game.turn,
            participants: majors(game),
            agenda,
        });
        events.push("World Congress session opened".into());
    }
    events
}
pub fn on_player_turn(_rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let bonus = policy_favor(game, actor);
    if let Some(p) = game.players.get_mut(actor) {
        p.diplomatic_favor = p.diplomatic_favor.saturating_add(bonus);
    }
    vec![]
}
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    let mut out = vec![];
    for o in ballot_options(rules, game, actor) {
        out.push(Command::Abstain { agenda: o.agenda });
        for side in [Side::A, Side::B] {
            for target in &o.targets {
                for votes in [1, 2, 3, o.max_votes]
                    .into_iter()
                    .collect::<std::collections::BTreeSet<_>>()
                {
                    if votes <= o.max_votes {
                        out.push(Command::Vote {
                            agenda: o.agenda,
                            side,
                            target: target.clone(),
                            votes,
                        });
                    }
                }
            }
        }
    }
    out.extend(
        legal_emergency(game, actor)
            .into_iter()
            .map(Command::Emergency),
    );
    out
}
pub fn validate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    if let Some(s) = &game.systems.congress.session {
        if s.opened > game.turn
            || s.agenda.is_empty()
            || s.participants.iter().any(|id| {
                game.players
                    .get(*id)
                    .is_none_or(|p| p.kind != PlayerKind::Major)
            })
            || s.participants
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != s.participants.len()
        {
            return Err("invalid Congress session participants or opening turn".into());
        }
        for a in &s.agenda {
            for (id, b) in &a.ballots {
                if !s.participants.contains(id) {
                    return Err("Congress ballot by nonparticipant".into());
                }
                if let Some(b) = b
                    && (b.votes == 0
                        || vote_cost(b.votes) != i64::from(b.cost)
                        || b.cost > b.favor_before
                        || !stored_target_valid(rules, game, a.resolution, &b.target))
                {
                    return Err("invalid persisted Congress ballot".into());
                }
            }
        }
    }
    for e in game
        .systems
        .congress
        .active
        .iter()
        .chain(&game.systems.congress.history)
    {
        if !stored_target_valid(rules, game, e.resolution, &e.target) {
            return Err("invalid Congress enactment target".into());
        }
    }
    validate_emergency_state(game)
}

fn stored_target_valid(
    rules: &Ruleset,
    game: &Game,
    resolution: Resolution,
    target: &Target,
) -> bool {
    match target {
        Target::Player(p) => {
            matches!(
                resolution,
                Resolution::DiplomaticVictory | Resolution::TradePolicy
            ) && game.players.contains(*p)
        }
        _ => targets(rules, game, resolution).contains(target),
    }
}
