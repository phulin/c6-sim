//! Explicit ordinary scored competitions, authoritative clocks, and real prizes.
use super::scoring::{PrizeRequirement, StockPrize};
use super::*;
use crate::civilization::{self, ContentKind};
use crate::model::DistrictKind;

const SCORED_LOCKOUT_TURNS: u32 = 60;
const AQUATICS_CENTER: &str = "aquatic_center";
const LEGACY_AQUATICS_CENTER: &str = "aquatics_center";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) enum ScoredDiscussion {
    Pending {
        created: u32,
        members: Vec<PlayerId>,
    },
    /// Index into the append-only competition leaderboards.
    Started {
        index: usize,
    },
    Rejected {
        end: u32,
    },
}

pub(crate) fn remove_scored_discussion_member(game: &mut Game, actor: PlayerId) {
    let stock = game.ruleset_id == crate::content::STOCK_RULESET_ID;
    let state = &mut game.systems.congress;
    for discussion in state.scored_discussions.values_mut() {
        match discussion {
            ScoredDiscussion::Pending { members, .. } => members.retain(|&member| member != actor),
            ScoredDiscussion::Started { index } => {
                let competition = &mut state.scored[*index];
                if !competition.resolved
                    || stock
                        && game.turn.saturating_sub(competition.deadline) < SCORED_LOCKOUT_TURNS
                {
                    competition.members.retain(|&member| member != actor);
                    if stock {
                        state.stock_scored.insert(*index);
                    } else {
                        competition.scores.remove(&actor);
                    }
                }
            }
            ScoredDiscussion::Rejected { .. } => {}
        }
    }
}

pub(super) fn draw_scored_discussion(rules: &Ruleset, game: &mut Game) -> Option<ScoredKind> {
    use crate::civilization::traits::{Trait, has};

    let members = majors(game);
    let state = &mut game.systems.congress;
    if members.len() >= 2 {
        let has_nobel_prize = members
            .iter()
            .any(|&actor| has(rules, game.players.get(actor).unwrap(), Trait::NobelPrize));
        for kind in ScoredKind::ALL {
            if kind.available_in(game.world.era, has_nobel_prize)
                && !state.scored.iter().any(|c| c.kind == kind && !c.resolved)
            {
                state
                    .scored_discussions
                    .entry(kind)
                    .or_insert_with(|| ScoredDiscussion::Pending {
                        created: game.turn,
                        members: members.clone(),
                    });
            }
        }
    }
    let pending: Vec<_> = ScoredKind::ALL
        .into_iter()
        .filter(|kind| {
            matches!(
                state.scored_discussions.get(kind),
                Some(ScoredDiscussion::Pending { .. })
            )
        })
        .collect();
    let index = game.rng.gameplay.below(pending.len() as u32)? as usize;
    Some(pending[index])
}

pub(super) fn resolve_scored_discussion(
    game: &mut Game,
    kind: ScoredKind,
    ballots: &BTreeMap<PlayerId, Option<Ballot>>,
    events: &mut Vec<String>,
) -> bool {
    let state = &game.systems.congress;
    let Some(ScoredDiscussion::Pending { created, members }) = state.scored_discussions.get(&kind)
    else {
        return false;
    };
    let created = *created;
    let signed_votes = |ballot: &Ballot| match ballot.side {
        Side::A => i64::from(ballot.votes),
        Side::B => -i64::from(ballot.votes),
    };
    let missing_votes = members
        .iter()
        .filter(|&&actor| {
            living_major(game, actor).is_ok()
                && ballots
                    .get(&actor)
                    .and_then(Option::as_ref)
                    .is_none_or(|ballot| ballot.votes == 0)
        })
        .count() as i64;
    // Keep every submitted vote in the total, even after elimination. Only current
    // prospective members can default or qualify for enrollment.
    let net = ballots.values().flatten().map(signed_votes).sum::<i64>() - missing_votes;
    let enrolled: Vec<_> = members
        .iter()
        .copied()
        .filter(|&actor| {
            living_major(game, actor).is_ok()
                && ballots
                    .get(&actor)
                    .and_then(Option::as_ref)
                    .is_some_and(|ballot| signed_votes(ballot) > 0)
        })
        .collect();
    let approved = net > 0 && !enrolled.is_empty();
    let side = if approved { Side::A } else { Side::B };
    for (&actor, ballot) in ballots {
        if let Some(ballot) = ballot
            && ballot.side != side
            && living_major(game, actor).is_ok()
        {
            add_favor(game, actor, ballot.cost);
        }
    }

    let state = &game.systems.congress;
    let (discussion, expires) = if approved {
        let index = state.scored.len();
        let deadline = game.turn.saturating_add(scaled_thirty_turn_duration(game));
        start_scored(game, kind, deadline, enrolled);
        if game.ruleset_id == crate::content::STOCK_RULESET_ID {
            game.systems.congress.stock_scored.insert(index);
        }
        (ScoredDiscussion::Started { index }, deadline)
    } else {
        (ScoredDiscussion::Rejected { end: created }, created)
    };
    let state = &mut game.systems.congress;
    state.scored_discussions.insert(kind, discussion);
    state.history.push(Enactment {
        resolution: Resolution::ScoredCompetition(kind),
        side,
        target: Target::Competition(kind),
        expires,
    });
    let outcome = if approved { "approved" } else { "rejected" };
    events.push(format!("Scored competition {} {outcome}", kind.name()));
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScoredCompetition {
    pub kind: ScoredKind,
    pub opened: u32,
    /// Scheduled completion round, replaced with the last scoring round on stock completion.
    pub deadline: u32,
    pub members: Vec<PlayerId>,
    /// Raw signed thousandths of a competition point, retained for former stock members.
    pub scores: BTreeMap<PlayerId, i64>,
    pub last_scored_turn: u32,
    pub resolved: bool,
}
/// Published leaderboard and clock for a scored competition.
#[derive(Clone, Debug, Serialize)]
pub struct ScoredCompetitionProgress<'a> {
    pub kind: ScoredKind,
    pub opened: u32,
    /// Scheduled completion round, or the last scoring round after stock completion.
    pub deadline: u32,
    pub members: &'a [PlayerId],
    /// Raw scores in thousandths of a competition point.
    pub scores: &'a BTreeMap<PlayerId, i64>,
    /// Current standings of enrolled members under the stock competition rules.
    /// Players outside this map are unranked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standings: Option<BTreeMap<PlayerId, CompetitionStanding>>,
    pub resolved: bool,
}

impl State {
    fn is_scored_discussion(&self, index: usize, kind: ScoredKind) -> bool {
        matches!(
            self.scored_discussions.get(&kind),
            Some(ScoredDiscussion::Started { index: started }) if *started == index
        )
    }

    fn is_stock_scored(&self, index: usize, kind: ScoredKind) -> bool {
        self.stock_scored.contains(&index) || self.is_scored_discussion(index, kind)
    }
}

pub(crate) fn scored_competition_views(
    game: &Game,
) -> impl Iterator<Item = ScoredCompetitionProgress<'_>> + '_ {
    let state = &game.systems.congress;
    state.scored.iter().enumerate().map(move |(index, c)| {
        let stock = game.ruleset_id == crate::content::STOCK_RULESET_ID
            && state.is_stock_scored(index, c.kind);
        ScoredCompetitionProgress {
            kind: c.kind,
            opened: c.opened,
            deadline: c.deadline,
            members: &c.members,
            scores: &c.scores,
            standings: stock.then(|| scoring::stock_standings(&c.members, &c.scores)),
            resolved: c.resolved,
        }
    })
}

pub(super) fn start_scored(
    game: &mut Game,
    kind: ScoredKind,
    deadline: u32,
    members: Vec<PlayerId>,
) {
    if members.is_empty() {
        return;
    }
    let scores = members.iter().map(|id| (*id, 0)).collect();
    game.systems.congress.scored.push(ScoredCompetition {
        kind,
        opened: game.turn,
        deadline,
        members,
        scores,
        last_scored_turn: game.turn,
        resolved: false,
    });
}
pub fn add_favor(game: &mut Game, actor: PlayerId, amount: i32) {
    if let Some(player) = game.players.get_mut(actor) {
        player.diplomatic_favor = player.diplomatic_favor.saturating_add(amount).max(0);
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct FavorSnapshot {
    balance: i32,
    // Read at the next global round, before any owner records another balance.
    pending_gain: i32,
}

pub(crate) fn sample_owner_favor(game: &mut Game, actor: PlayerId) {
    let Some(player) = game.players.get(actor).filter(|p| is_living_major(p)) else {
        return;
    };
    let snapshot = game
        .systems
        .congress
        .favor_snapshots
        .entry(actor)
        .or_default();
    snapshot.pending_gain = player
        .diplomatic_favor
        .saturating_sub(snapshot.balance)
        .max(0);
    snapshot.balance = player.diplomatic_favor;
}

pub(super) fn score_nobel_peace_round(game: &mut Game) {
    let state = &mut game.systems.congress;
    for (&actor, snapshot) in &mut state.favor_snapshots {
        let gain = std::mem::take(&mut snapshot.pending_gain);
        if gain == 0
            || game
                .players
                .get(actor)
                .is_none_or(|player| !is_living_major(player))
        {
            continue;
        }
        for competition in &mut state.scored {
            if !competition.resolved
                && competition.deadline > game.turn
                && competition.kind == ScoredKind::NobelPeace
                && competition.members.contains(&actor)
            {
                let score = competition.scores.entry(actor).or_default();
                *score = score.saturating_add(i64::from(gain) * 1000);
            }
        }
    }
}

/// Credit only favor awarded for successful emergency/competition completion.
/// Includes prize tiers and successful emergency defenses.
pub(super) fn award_completion_favor(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    amount: i32,
) {
    let amount = amount.max(0);
    let doubled = game.players.get(actor).is_some_and(|player| {
        crate::civilization::traits::has(
            rules,
            player,
            crate::civilization::traits::Trait::FourFacesPeace,
        )
    });
    let reward = if doubled {
        amount.saturating_mul(2)
    } else {
        amount
    };
    add_favor(game, actor, reward);
}
pub fn on_gp_points(game: &mut Game, actor: PlayerId, class: crate::culture::Class, amount: i32) {
    on_gp_points_delta(game, actor, class, amount, i64::from(amount) / 100);
}

/// Record one bank change with the precision required by each competition.
pub(crate) fn on_gp_points_delta(
    game: &mut Game,
    actor: PlayerId,
    class: crate::culture::Class,
    hundredths: i32,
    whole_points: i64,
) {
    if (hundredths <= 0 && whole_points <= 0)
        || game.players.get(actor).is_none_or(|player| !player.alive)
    {
        return;
    }
    let state = &mut game.systems.congress;
    let stock_ruleset = game.ruleset_id == crate::content::STOCK_RULESET_ID;
    for index in 0..state.scored.len() {
        let c = &state.scored[index];
        if c.resolved || c.deadline <= game.turn || !c.members.contains(&actor) {
            continue;
        }
        let stock = stock_ruleset && state.is_stock_scored(index, c.kind);
        let increment = match (stock, c.kind) {
            (true, ScoredKind::WorldsFair) => scoring::stock_worlds_fair_score(class, whole_points),
            (true, ScoredKind::NobelPhysics | ScoredKind::NobelLiterature) => c
                .kind
                .event_score(ScoreEvent::GreatPersonPoints {
                    class,
                    points: whole_points,
                })
                .saturating_mul(1000),
            _ => {
                // ScoreEvent uses whole game units. Convert credited hundredths to thousandths.
                let weight = c
                    .kind
                    .event_score(ScoreEvent::GreatPersonPoints { class, points: 1 });
                i64::from(hundredths.max(0))
                    .saturating_mul(10)
                    .saturating_mul(weight)
            }
        };
        if increment > 0 {
            let score = state.scored[index].scores.entry(actor).or_default();
            *score = score.saturating_add(increment);
        }
    }
}
pub(crate) fn decommissioned_plant(key: &str) -> Option<&'static str> {
    match key {
        "decommission_coal_power_plant" => Some("coal_power_plant"),
        "decommission_oil_power_plant" => Some("oil_power_plant"),
        "decommission_nuclear_power_plant" => Some("nuclear_power_plant"),
        _ => None,
    }
}
pub fn competition_project_allowed(game: &Game, actor: PlayerId, key: &str) -> bool {
    let kind = match key {
        "train_athletes" => ScoredKind::WorldGames,
        "train_astronauts" => ScoredKind::InternationalSpaceStation,
        key if decommissioned_plant(key).is_some() => ScoredKind::ClimateAccords,
        "send_aid" => return send_aid_project_allowed(game, actor),
        _ => return true,
    };
    let state = &game.systems.congress;
    let stock_ruleset = game.ruleset_id == crate::content::STOCK_RULESET_ID;
    state.scored.iter().enumerate().any(|(index, c)| {
        !c.resolved
            && c.deadline > game.turn
            && c.kind == kind
            && c.members.contains(&actor)
            && (!stock_ruleset || !state.is_stock_scored(index, kind) || game.turn > c.opened)
    })
}
pub fn on_competition_project(game: &mut Game, actor: PlayerId, key: &str) {
    let event = match key {
        "train_athletes" => ScoreEvent::TrainAthletes,
        "train_astronauts" => ScoreEvent::TrainAstronauts,
        key if decommissioned_plant(key).is_some() => ScoreEvent::DecommissionPowerPlant,
        "send_aid" => {
            send_aid_project_completed(game, actor);
            return;
        }
        _ => return,
    };
    if game.players.get(actor).is_none_or(|player| !player.alive) {
        return;
    }
    let state = &mut game.systems.congress;
    let stock_ruleset = game.ruleset_id == crate::content::STOCK_RULESET_ID;
    for index in 0..state.scored.len() {
        let c = &state.scored[index];
        let stock = stock_ruleset && state.is_stock_scored(index, c.kind);
        let points = c.kind.event_score(event);
        // A stock ballot sets the expiry immediately. Its project grants begin a round later.
        let open = if stock {
            c.deadline != 0
        } else {
            c.deadline > game.turn
        };
        if open && !c.resolved && points > 0 && c.members.contains(&actor) {
            let score = state.scored[index].scores.entry(actor).or_default();
            *score = score.saturating_add(points.saturating_mul(1000));
        }
    }
}

fn stock_infrastructure_count<'a>(
    rules: &Ruleset,
    kind: ContentKind,
    base: &str,
    installed: impl Iterator<Item = &'a str>,
) -> i64 {
    let mut exact = 0;
    let mut replacements = 0;
    for actual in installed {
        if actual == base {
            exact += 1;
        } else if rules.unique_content.get(actual).is_some_and(|definition| {
            definition.kind == kind && definition.replaces.as_deref() == Some(base)
        }) {
            replacements += 1;
        }
    }
    if exact > 0 { exact } else { replacements }
}

fn infrastructure_score(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    kind: ScoredKind,
    stock: bool,
) -> i64 {
    let districts = || {
        game.districts
            .iter()
            .map(|(_, district)| district)
            .filter(|district| {
                crate::production::district_completed(district)
                    && game
                        .cities
                        .get(district.city)
                        .is_some_and(|city| city.owner == actor)
            })
    };
    let event = match kind {
        ScoredKind::WorldGames => {
            let buildings = || {
                districts().flat_map(|district| district.buildings.installed().map(String::as_str))
            };
            let count = |base| {
                if stock {
                    stock_infrastructure_count(rules, ContentKind::Building, base, buildings())
                } else {
                    buildings().filter(|&actual| actual == base).count() as i64
                }
            };
            let aquatic_center = if stock {
                AQUATICS_CENTER
            } else {
                LEGACY_AQUATICS_CENTER
            };
            ScoreEvent::AthleticBuildings(count("stadium") + count(aquatic_center))
        }
        ScoredKind::InternationalSpaceStation => {
            let types = || districts().map(|district| district.kind.as_str());
            let (campuses, spaceports) = if stock {
                (
                    stock_infrastructure_count(
                        rules,
                        ContentKind::District,
                        DistrictKind::Campus.as_str(),
                        types(),
                    ),
                    stock_infrastructure_count(
                        rules,
                        ContentKind::District,
                        DistrictKind::Spaceport.as_str(),
                        types(),
                    ),
                )
            } else {
                (
                    types()
                        .filter(|actual| {
                            civilization::is_kind(
                                rules,
                                ContentKind::District,
                                actual,
                                DistrictKind::Campus.as_str(),
                            )
                        })
                        .count() as i64,
                    types()
                        .filter(|&actual| actual == DistrictKind::Spaceport.as_str())
                        .count() as i64,
                )
            };
            ScoreEvent::SpaceInfrastructure {
                campuses,
                spaceports,
            }
        }
        _ => return 0,
    };
    kind.event_score(event).saturating_mul(1000)
}

fn recurring_scores(
    rules: &Ruleset,
    game: &Game,
    c: &ScoredCompetition,
    living: &[PlayerId],
    stock: bool,
) -> Vec<(PlayerId, i64)> {
    let members = c
        .members
        .iter()
        .copied()
        .filter(|actor| living.contains(actor));
    match c.kind {
        ScoredKind::ClimateAccords if stock => {
            let Some(sample) = crate::environment::carbon_round_sample(game)
                .filter(|sample| sample.turn == game.turn)
            else {
                return Vec::new();
            };
            let highest = living
                .iter()
                .filter_map(|actor| sample.changes.get(actor).copied())
                .max()
                .unwrap_or_default()
                .max(0);
            members
                .filter_map(|actor| {
                    let change = sample.changes.get(&actor)?;
                    let event = ScoreEvent::AvoidedEmissions(highest.saturating_sub(*change));
                    Some((actor, c.kind.event_score(event).saturating_mul(1000)))
                })
                .collect()
        }
        ScoredKind::ClimateAccords => {
            let emissions = |actor: PlayerId| {
                i64::from(
                    game.systems
                        .environment
                        .emissions
                        .get(&actor)
                        .copied()
                        .unwrap_or(0),
                )
            };
            let highest = living.iter().copied().map(emissions).max().unwrap_or(0);
            members
                .map(|actor| (actor, highest.saturating_sub(emissions(actor)).max(0)))
                .collect()
        }
        ScoredKind::WorldGames | ScoredKind::InternationalSpaceStation => members
            .map(|actor| {
                (
                    actor,
                    infrastructure_score(rules, game, actor, c.kind, stock),
                )
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub(super) fn scored_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let mut events = vec![];
    let living = majors(game);
    for i in 0..game.systems.congress.scored.len() {
        let state = &game.systems.congress;
        let c = &state.scored[i];
        if c.resolved {
            continue;
        }
        let stock = state.is_scored_discussion(i, c.kind);
        let stock_prizes = stock && game.ruleset_id == crate::content::STOCK_RULESET_ID;
        let empty = stock_prizes
            && game.turn > c.opened
            && !c.members.iter().any(|actor| living.contains(actor));
        let last_scoring_turn = if empty {
            c.deadline.min(game.turn).saturating_sub(1).max(c.opened)
        } else {
            c.deadline.saturating_sub(u32::from(stock))
        };
        let scores = if c.last_scored_turn < game.turn && game.turn <= last_scoring_turn {
            recurring_scores(rules, game, c, &living, stock_prizes)
        } else {
            Vec::new()
        };
        let c = &mut game.systems.congress.scored[i];
        for (actor, increment) in scores {
            let s = c.scores.entry(actor).or_default();
            *s = s.saturating_add(increment);
        }
        c.last_scored_turn = game.turn.min(last_scoring_turn);
        if game.turn < c.deadline && !empty {
            continue;
        }
        c.resolved = true;
        c.deadline = if stock_prizes {
            game.turn.saturating_sub(1).max(c.opened)
        } else {
            last_scoring_turn
        };
        let kind = c.kind;
        let eligible_scores: Vec<_> = c
            .members
            .iter()
            .copied()
            .filter(|actor| living.contains(actor))
            .map(|actor| (actor, c.scores.get(&actor).copied().unwrap_or(0)))
            .collect();
        if stock_prizes {
            award_stock_prizes(
                rules,
                game,
                &eligible_scores,
                scoring::stock_prizes(kind),
                &mut events,
            );
        } else {
            for (actor, medals) in scoring::medals(&eligible_scores.into_iter().collect()) {
                if medals != scoring::Medals::default() {
                    award_prizes(
                        rules,
                        game,
                        actor,
                        scoring::prizes(kind, medals),
                        &mut events,
                    );
                }
            }
        }
        if stock {
            events.push(format!("Scored competition {} completed", kind.name()));
        } else {
            events.push(format!("Scored competition {kind:?} completed"));
        }
    }
    let state = &mut game.systems.congress;
    state.scored_discussions.retain(|_, discussion| {
        let end = match discussion {
            ScoredDiscussion::Pending { .. } => return true,
            ScoredDiscussion::Started { index } => {
                let competition = &state.scored[*index];
                if !competition.resolved {
                    return true;
                }
                // A legacy snapshot may still rely on this discussion to identify the instance.
                if game.turn.saturating_sub(competition.deadline) >= SCORED_LOCKOUT_TURNS
                    && game.ruleset_id == crate::content::STOCK_RULESET_ID
                {
                    state.stock_scored.insert(*index);
                }
                competition.deadline
            }
            ScoredDiscussion::Rejected { end } => *end,
        };
        game.turn.saturating_sub(end) < SCORED_LOCKOUT_TURNS
    });
    events
}

pub(super) fn award_stock_prizes(
    rules: &Ruleset,
    game: &mut Game,
    enrollment: &[(PlayerId, i64)],
    prizes: &[(PrizeRequirement, StockPrize)],
    events: &mut Vec<String>,
) {
    let medals = scoring::stock_medals(enrollment.iter().copied());
    for &(requirement, ref prize) in prizes {
        let mut recipients: Vec<_> = medals
            .iter()
            .filter(|&(_, &medals)| requirement.met(medals))
            .filter_map(|(&actor, _)| {
                // Capital components sort by their owner-local city slot, then owner.
                let slot = if matches!(prize, StockPrize::GreatPerson(_)) {
                    let player = game.players.get(actor)?;
                    let capital = player.capital?;
                    crate::lifecycle::occupied_city_slots(player)
                        .find(|&(_, city)| city == capital)?
                        .0
                } else {
                    0
                };
                Some((slot, actor))
            })
            .collect();
        recipients.sort_unstable();
        for (_, actor) in recipients {
            match *prize {
                StockPrize::VictoryPoints(amount) => award_victory_points(game, actor, amount),
                StockPrize::Favor(amount) => award_completion_favor(rules, game, actor, amount),
                StockPrize::GreatPerson(class) => {
                    if let Err(reason) =
                        crate::culture::grant_competition_person(rules, game, actor, class)
                    {
                        events.push(format!("No remaining {class:?} prize: {reason}"));
                    }
                }
                StockPrize::ResearchBoosts {
                    kind,
                    count,
                    first_era,
                    last_era,
                } => award_stock_boosts(rules, game, actor, kind, count, first_era..=last_era),
                StockPrize::Bonus(ref bonus) => award_bonuses(game, actor, bonus),
            }
        }
    }
}

fn award_victory_points(game: &mut Game, actor: PlayerId, amount: u32) {
    if let Some(player) = game.players.get_mut(actor) {
        player.diplomatic_victory_points = player.diplomatic_victory_points.saturating_add(amount);
    }
}

fn award_great_person(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    class: crate::culture::Class,
    events: &mut Vec<String>,
) {
    if let Err(reason) = crate::culture::grant_person(rules, game, actor, class) {
        events.push(format!("No remaining {class:?} prize: {reason}"));
    }
}

fn award_stock_boosts(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    kind: crate::research::ResearchKind,
    count: u32,
    eras: std::ops::RangeInclusive<Era>,
) {
    use crate::{research::ResearchKind, standard_rules::definition_order};

    let definitions = kind.definitions(rules);
    let order = match kind {
        ResearchKind::Civic => definition_order::CIVICS,
        ResearchKind::Technology => definition_order::TECHNOLOGIES,
    };
    let player = game.players.get(actor).unwrap();
    let mut choices: Vec<_> = order
        .iter()
        .copied()
        .filter_map(|key| {
            let era = definitions.get(key)?.era;
            (eras.contains(&era)
                && crate::research_boosts::catalog::stock_boost_percent(kind, key).is_some()
                && kind.can_receive_boost(player, key)
                && crate::research::full_cost(rules, game, kind, key).is_some())
            .then_some((key, era))
        })
        .collect();
    // Rewards visit era rows in order, then research definitions within each era.
    choices.sort_by_key(|&(_, era)| era);
    for _ in 0..count {
        if choices.is_empty() {
            break;
        }
        let index = game.rng.gameplay.native_below(choices.len() as u16) as usize;
        let (key, _) = choices.remove(index);
        let _ = crate::research::grant_boost(rules, game, actor, key, kind);
    }
}

fn award_prizes(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    p: Prizes,
    events: &mut Vec<String>,
) {
    award_victory_points(game, actor, p.victory_points);
    award_completion_favor(rules, game, actor, p.favor);
    if p.free_civics > 0 {
        let credit = game
            .systems
            .congress
            .prize_credits
            .entry(actor)
            .or_default();
        credit.free_civics = credit.free_civics.saturating_add(p.free_civics);
        on_civic_selected(rules, game, actor);
    }
    award_bonuses(game, actor, &p.bonuses);
    for _ in 0..p.random_technology_boosts {
        let player = game.players.get(actor).unwrap();
        let mut choices: Vec<_> = rules
            .technologies
            .iter()
            .filter(|(key, _)| {
                crate::research::ResearchKind::Technology.can_receive_boost(player, key)
            })
            .collect();
        // Independent public profile: prefer researchable boosts, then any unearned boost.
        let reachable: Vec<_> = choices
            .iter()
            .filter(|(_, d)| {
                d.prerequisites
                    .iter()
                    .all(|k| player.technologies.contains(k))
            })
            .copied()
            .collect();
        if !reachable.is_empty() {
            choices = reachable;
        }
        if let Some(n) = game.rng.gameplay.below(choices.len() as u32) {
            let key = choices[n as usize].0.clone();
            crate::civilization::complete::grant_boost(rules, game, actor, &key, false);
        }
    }
    for (class, count) in p.great_people {
        for _ in 0..count {
            award_great_person(rules, game, actor, class, events);
        }
    }
}

fn award_bonuses(game: &mut Game, actor: PlayerId, amount: &CompetitionBonuses) {
    let bonus = game.systems.congress.bonuses.entry(actor).or_default();
    bonus.recruitment_point_credit = bonus
        .recruitment_point_credit
        .saturating_add(amount.recruitment_point_credit);
    bonus.free_great_person_points = bonus
        .free_great_person_points
        .saturating_add(amount.free_great_person_points);
    bonus.campus_tourism = bonus.campus_tourism.saturating_add(amount.campus_tourism);
    bonus.athletic_tourism = bonus
        .athletic_tourism
        .saturating_add(amount.athletic_tourism);
    bonus.rock_album_sales = bonus
        .rock_album_sales
        .saturating_add(amount.rock_album_sales);
    bonus.rock_purchase_discount = bonus
        .rock_purchase_discount
        .saturating_add(amount.rock_purchase_discount)
        .min(100);
    bonus.university_resources = bonus
        .university_resources
        .saturating_add(amount.university_resources);
    bonus.laboratory_resources = bonus
        .laboratory_resources
        .saturating_add(amount.laboratory_resources);
    bonus.expedition_speed = bonus
        .expedition_speed
        .saturating_add(amount.expedition_speed);
    bonus.space_production_percent = bonus
        .space_production_percent
        .saturating_add(amount.space_production_percent);
}
pub fn competition_tourism(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let Some(b) = game.systems.congress.bonuses.get(&c.owner) else {
        return 0;
    };
    let stock = game.ruleset_id == crate::content::STOCK_RULESET_ID;
    c.districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .map(|d| {
            let aquatic_center = d.building_operational(LEGACY_AQUATICS_CENTER)
                || stock && d.building_operational(AQUATICS_CENTER);
            i32::from(
                crate::production::district_operational(d)
                    && crate::civilization::is_kind(
                        rules,
                        crate::civilization::ContentKind::District,
                        d.kind.as_str(),
                        DistrictKind::Campus.as_str(),
                    ),
            )
            .saturating_mul(b.campus_tourism)
                + (i32::from(d.building_operational("stadium")) + i32::from(aquatic_center))
                    * b.athletic_tourism
        })
        .sum::<i32>()
        .saturating_mul(100)
}
pub fn great_person_cost_credit(game: &Game, actor: PlayerId) -> i32 {
    game.systems
        .congress
        .bonuses
        .get(&actor)
        .map_or(0, |b| b.recruitment_point_credit.saturating_mul(100))
}

pub(crate) fn free_great_person_points(game: &Game, actor: PlayerId) -> i32 {
    game.systems
        .congress
        .bonuses
        .get(&actor)
        .map_or(0, |b| b.free_great_person_points.saturating_mul(100))
}
pub fn rock_album_sales(game: &Game, actor: PlayerId) -> u32 {
    game.systems
        .congress
        .bonuses
        .get(&actor)
        .map_or(0, |b| b.rock_album_sales)
}
pub fn rock_purchase_discount(game: &Game, actor: PlayerId) -> i32 {
    game.systems
        .congress
        .bonuses
        .get(&actor)
        .map_or(0, |b| b.rock_purchase_discount)
}
pub fn resource_accumulation_bonus(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let Some(b) = game.systems.congress.bonuses.get(&c.owner) else {
        return 0;
    };
    c.districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .flat_map(|district| district.operating_buildings())
        .map(|key| {
            i32::from(crate::civilization::is_kind(
                rules,
                crate::civilization::ContentKind::Building,
                key,
                "university",
            )) * b.university_resources
                + i32::from(crate::civilization::is_kind(
                    rules,
                    crate::civilization::ContentKind::Building,
                    key,
                    "research_lab",
                )) * b.laboratory_resources
        })
        .sum()
}
pub fn expedition_speed_bonus(game: &Game, actor: PlayerId) -> u32 {
    game.systems
        .congress
        .bonuses
        .get(&actor)
        .map_or(0, |b| b.expedition_speed)
}
pub fn space_production_bonus(game: &Game, actor: PlayerId) -> i32 {
    game.systems
        .congress
        .bonuses
        .get(&actor)
        .map_or(0, |b| b.space_production_percent)
}

pub fn install_rules(rules: &mut Ruleset) {
    for (key, name, district, cost) in [
        ("send_aid", "Send Aid", DistrictKind::CityCenter, 200),
        (
            "train_athletes",
            "Train Athletes",
            DistrictKind::CityCenter,
            200,
        ),
        (
            "train_astronauts",
            "Train Astronauts",
            DistrictKind::Spaceport,
            200,
        ),
        (
            "decommission_coal_power_plant",
            "Decommission Coal Power Plant",
            DistrictKind::IndustrialZone,
            400,
        ),
        (
            "decommission_oil_power_plant",
            "Decommission Oil Power Plant",
            DistrictKind::IndustrialZone,
            400,
        ),
        (
            "decommission_nuclear_power_plant",
            "Decommission Nuclear Power Plant",
            DistrictKind::IndustrialZone,
            400,
        ),
    ] {
        rules.projects.insert(
            key.into(),
            crate::rules::ProjectDef {
                name: name.into(),
                cost: cost * 100,
                district: Some(district),
                ..Default::default()
            },
        );
    }
}

pub(super) fn validate_competition_state(game: &Game) -> Result<(), String> {
    let state = &game.systems.congress;
    for (kind, discussion) in &state.scored_discussions {
        let valid = match discussion {
            ScoredDiscussion::Pending { created, members } => {
                *created <= game.turn
                    && members.windows(2).all(|pair| pair[0] < pair[1])
                    && members.iter().all(|&actor| {
                        game.players
                            .get(actor)
                            .is_some_and(|player| player.kind == PlayerKind::Major)
                    })
            }
            ScoredDiscussion::Started { index } => state
                .scored
                .get(*index)
                .is_some_and(|competition| competition.kind == *kind),
            ScoredDiscussion::Rejected { end } => *end <= game.turn,
        };
        if !valid {
            return Err("invalid persisted scored competition discussion".into());
        }
    }
    if state.favor_snapshots.iter().any(|(&actor, snapshot)| {
        snapshot.balance < 0
            || snapshot.pending_gain < 0
            || snapshot.pending_gain > snapshot.balance
            || game
                .players
                .get(actor)
                .is_none_or(|player| player.kind != PlayerKind::Major)
    }) {
        return Err("invalid persisted Diplomatic Favor round state".into());
    }
    let stock_rules = game.ruleset_id == crate::content::STOCK_RULESET_ID;
    if !state.stock_scored.is_empty()
        && (!stock_rules
            || state
                .stock_scored
                .iter()
                .any(|&index| index >= state.scored.len()))
    {
        return Err("invalid persisted stock scored competition index".into());
    }
    for (index, competition) in state.scored.iter().enumerate() {
        let discussion = state.is_scored_discussion(index, competition.kind);
        let stock = stock_rules && (discussion || state.stock_scored.contains(&index));
        if competition.opened > game.turn
            || competition.deadline < competition.opened
            || (competition.deadline == competition.opened && !competition.resolved)
            || competition.last_scored_turn < competition.opened
            || competition.last_scored_turn > game.turn
            || (!competition.resolved && !discussion && (stock || competition.members.is_empty()))
            || competition
                .members
                .iter()
                .any(|id| !competition.scores.contains_key(id))
            || competition.scores.keys().any(|id| {
                game.players
                    .get(*id)
                    .is_none_or(|p| p.kind != PlayerKind::Major)
            })
            || competition
                .members
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != competition.members.len()
            || (!stock
                && (competition.scores.len() != competition.members.len()
                    || competition.scores.values().any(|&score| score < 0)))
        {
            return Err("invalid persisted scored competition".into());
        }
    }
    if game
        .systems
        .congress
        .prize_credits
        .keys()
        .chain(game.systems.congress.bonuses.keys())
        .any(|id| !game.players.contains(*id))
    {
        return Err("Congress prize belongs to unknown player".into());
    }
    for bonus in game.systems.congress.bonuses.values() {
        if bonus.recruitment_point_credit < 0
            || bonus.free_great_person_points < 0
            || bonus.campus_tourism < 0
            || bonus.athletic_tourism < 0
            || !(0..=100).contains(&bonus.rock_purchase_discount)
            || bonus.university_resources < 0
            || bonus.laboratory_resources < 0
            || bonus.space_production_percent < 0
        {
            return Err("invalid persisted Congress prize bonus".into());
        }
    }
    Ok(())
}

/// A free-civic prize finishes the externally selected civic. With no selection,
/// its credit waits for the ordinary ChooseCivic command; no new modal policy.
pub fn on_civic_selected(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> bool {
    on_civic_selected_with_planning(rules, game, actor, None)
}

pub(crate) fn on_civic_selected_with_planning(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    compiled: Option<&crate::research::planning::Compiled>,
) -> bool {
    if game
        .systems
        .congress
        .prize_credits
        .get(&actor)
        .is_none_or(|credit| credit.free_civics == 0)
    {
        return false;
    }
    let Some(key) = game
        .players
        .get(actor)
        .and_then(|p| p.civic_research.selected.clone())
    else {
        return false;
    };
    if crate::engine::grant_research_with_planning(rules, game, actor, &key, true, compiled)
        == Ok(true)
    {
        game.systems
            .congress
            .prize_credits
            .get_mut(&actor)
            .unwrap()
            .free_civics -= 1;
        true
    } else {
        false
    }
}
