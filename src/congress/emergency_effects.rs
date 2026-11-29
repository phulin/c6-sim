//! Concrete active and permanent emergency consumers.
use super::*;
fn active_member(game: &Game, c: &Competition, actor: PlayerId) -> bool {
    active_competition(game, c)
        && c.responses.get(&actor) == Some(&true)
        && game.players.get(actor).is_some_and(|p| p.alive)
}

fn active_competition(game: &Game, competition: &Competition) -> bool {
    competition.started && !competition.resolved && competition.deadline > game.turn
}
pub fn emergency_combat_bonus(game: &Game, attacker: PlayerId, defender: PlayerId) -> i32 {
    let active: i32 = game
        .systems
        .congress
        .competitions
        .iter()
        .filter(|c| c.started && !c.resolved && c.deadline > game.turn)
        .map(|c| {
            let Some(kind) = c.kind.armed() else { return 0 };
            let target = c.kind.aggressor();
            if active_member(game, c, attacker) && target == Some(defender) {
                kind.active_member_strength()
            } else if target == Some(attacker) && active_member(game, c, defender) {
                kind.active_target_strength()
            } else {
                0
            }
        })
        .sum();
    active
        + game
            .systems
            .congress
            .emergency_results
            .iter()
            .map(|result| result.strength_delta(attacker, defender))
            .sum::<i32>()
}
pub fn emergency_city_strike_bonus(game: &Game, attacker: PlayerId, defender: PlayerId) -> i32 {
    game.systems
        .congress
        .emergency_results
        .iter()
        .map(|result| result.target_city_strike(attacker, defender))
        .sum()
}
pub fn emergency_healing(game: &Game, actor: PlayerId, plot: PlotId) -> i32 {
    game.board
        .get(plot)
        .and_then(|plot| plot.owner)
        .map_or(0, |owner| {
            game.systems
                .congress
                .emergency_results
                .iter()
                .map(|result| result.healing(actor, owner))
                .sum()
        })
}
pub fn emergency_movement_bonus(game: &Game, actor: PlayerId, plot: PlotId) -> i32 {
    let owner = game.board.get(plot).and_then(|plot| plot.owner);
    game.systems
        .congress
        .competitions
        .iter()
        .filter(|c| active_member(game, c, actor) && c.kind.aggressor() == owner)
        .map(|c| c.kind.armed().map_or(0, ArmedKind::active_movement))
        .sum()
}
pub fn emergency_city_loyalty(game: &Game, city: CityId) -> i32 {
    game.systems
        .congress
        .competitions
        .iter()
        .filter(|c| {
            c.started
                && !c.resolved
                && c.deadline > game.turn
                && c.kind.city() == Some(city)
                && game
                    .cities
                    .get(city)
                    .is_some_and(|city| Some(city.owner) == c.kind.aggressor())
        })
        .map(|c| c.kind.armed().map_or(0, ArmedKind::active_city_loyalty))
        .sum()
}
pub fn emergency_trade_production(game: &Game, origin: PlayerId, destination: PlayerId) -> i32 {
    game.systems
        .congress
        .competitions
        .iter()
        .filter(|c| {
            origin != destination
                && matches!(c.kind, EmergencyKind::Betrayal { .. })
                && active_member(game, c, origin)
                && active_member(game, c, destination)
        })
        .count() as i32
        * 200
}
pub fn emergency_envoy_gold(game: &Game, actor: PlayerId) -> i32 {
    let Some(player) = game.players.get(actor) else {
        return 0;
    };
    game.systems
        .congress
        .emergency_results
        .iter()
        .map(|result| {
            result.member_envoy_income(
                actor,
                result.restored_owner,
                player
                    .envoys
                    .get(&result.restored_owner)
                    .copied()
                    .unwrap_or(0),
            )
        })
        .sum()
}
pub fn emergency_citystate_trade_gold(game: &Game, actor: PlayerId, destination: CityId) -> i32 {
    game.systems
        .congress
        .emergency_results
        .iter()
        .map(|result| result.target_city_state_trade_gold(actor, destination))
        .sum()
}
pub fn emergency_loyalty_pressure_delta(game: &Game, actor: PlayerId) -> i32 {
    game.systems
        .congress
        .emergency_results
        .iter()
        .map(|result| result.member_loyalty_pressure_delta(actor))
        .sum()
}
pub fn emergency_weariness_percent(game: &Game, actor: PlayerId, opponent: PlayerId) -> i32 {
    game.systems
        .congress
        .emergency_results
        .iter()
        .map(|result| result.war_weariness_percent(actor, opponent))
        .sum()
}
fn emergency_vision_members<'a>(
    game: &'a Game,
    competition: &'a Competition,
) -> impl Iterator<Item = PlayerId> + 'a {
    competition
        .responses
        .iter()
        .filter_map(|(&actor, &joined)| {
            (joined && game.players.get(actor).is_some_and(|p| p.alive)).then_some(actor)
        })
}

pub fn emergency_vision_partners(game: &Game, actor: PlayerId) -> Vec<PlayerId> {
    game.systems
        .congress
        .competitions
        .iter()
        .filter(|c| !c.kind.aid() && active_member(game, c, actor))
        .flat_map(|c| emergency_vision_members(game, c))
        .filter(|&id| id != actor)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

pub(crate) fn emergency_vision_groups(
    game: &Game,
) -> impl Iterator<Item = (u32, impl Iterator<Item = PlayerId> + '_)> + '_ {
    game.systems
        .congress
        .competitions
        .iter()
        .filter(|c| !c.kind.aid() && active_competition(game, c))
        .map(|c| (c.deadline, emergency_vision_members(game, c)))
}

/// A coalition cannot conclude peace with its target or attack fellow members.
/// The lock expires at the stored deadline even before round reconciliation.
pub fn emergency_war_locked(game: &Game, a: PlayerId, b: PlayerId) -> bool {
    game.systems.congress.competitions.iter().any(|c| {
        c.kind.armed().is_some()
            && ((active_member(game, c, a) && c.kind.aggressor() == Some(b))
                || (active_member(game, c, b) && c.kind.aggressor() == Some(a)))
    })
}
pub fn emergency_peace_locked(game: &Game, a: PlayerId, b: PlayerId) -> bool {
    a != b
        && game
            .systems
            .congress
            .competitions
            .iter()
            .any(|c| !c.kind.aid() && active_member(game, c, a) && active_member(game, c, b))
}
/// Announced emergency facts for external policies; pending votes remain private.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EmergencyView {
    pub kind: EmergencyKind,
    pub members: Vec<PlayerId>,
    /// Raw scores in thousandths of a point.
    pub scores: BTreeMap<PlayerId, i64>,
    /// Current standings of enrolled stock Aid Request contributors.
    /// Players outside this map are unranked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standings: Option<BTreeMap<PlayerId, CompetitionStanding>>,
    pub opens: u32,
    pub deadline: u32,
    pub started: bool,
    pub resolved: bool,
}
pub(crate) fn emergency_views(game: &Game) -> impl Iterator<Item = EmergencyView> + '_ {
    let state = &game.systems.congress;
    state
        .competitions
        .iter()
        .enumerate()
        .filter(|(_, c)| c.announced)
        .map(move |(index, c)| {
            let stock_aid = c.started && c.stock_aid(game);
            let members = if stock_aid {
                c.stock_aid_members(state, index).into_owned()
            } else if c.started {
                c.responses
                    .iter()
                    .filter(|(id, join)| **join && game.players.get(**id).is_some_and(|p| p.alive))
                    .map(|(id, _)| *id)
                    .collect()
            } else {
                vec![]
            };
            EmergencyView {
                kind: c.kind.clone(),
                standings: stock_aid.then(|| scoring::stock_standings(&members, &c.scores)),
                members,
                scores: if c.started {
                    c.scores.clone()
                } else {
                    BTreeMap::new()
                },
                opens: c.opens,
                deadline: c.deadline,
                started: c.started,
                resolved: c.resolved,
            }
        })
}
/// Contributions use semantic deaths, including retaliation and city/air attacks.
pub(super) fn emergency_on_event(game: &mut Game, event: &crate::engine::GameEvent) {
    if let crate::engine::GameEvent::UnitKilled {
        actor,
        victim_owner,
        ..
    } = *event
    {
        record_emergency_contribution(game, actor, victim_owner, 5);
    }
}

/// Grants track unresolved active laws until their lifecycle cleanup. Unlike
/// public queries, this intentionally includes a law at its deadline so its
/// already-granted movement can be revoked exactly once when it resolves.
fn movement_grant(game: &Game, actor: PlayerId, owner: Option<PlayerId>) -> i32 {
    game.systems
        .congress
        .competitions
        .iter()
        .filter(|c| {
            c.started
                && !c.resolved
                && c.responses.get(&actor) == Some(&true)
                && game.players.get(actor).is_some_and(|p| p.alive)
                && c.kind.aggressor() == owner
        })
        .map(|c| c.kind.armed().map_or(0, ArmedKind::active_movement))
        .sum()
}
pub(super) fn emergency_movement_grants(game: &Game) -> Vec<(UnitId, i32)> {
    game.units
        .iter()
        .map(|(id, unit)| {
            (
                id,
                movement_grant(
                    game,
                    unit.owner,
                    game.board.get(unit.plot).and_then(|p| p.owner),
                ),
            )
        })
        .collect()
}
/// Ownership changes affect only units on that plot. An already exhausted or
/// stopped unit keeps its zero remainder; its changed allowance is still stored.
pub(crate) fn emergency_plot_owner_changed(
    game: &mut Game,
    plot: PlotId,
    previous_owner: Option<PlayerId>,
) {
    let owner = game.board.get(plot).and_then(|p| p.owner);
    let changes: Vec<_> = game
        .units
        .iter()
        .filter(|(_, u)| u.plot == plot)
        .map(|(id, unit)| {
            (
                id,
                movement_grant(game, unit.owner, owner)
                    - movement_grant(game, unit.owner, previous_owner),
            )
        })
        .collect();
    for (id, delta) in changes {
        if delta != 0
            && let Some(unit) = game.units.get_mut(id)
        {
            if !unit.movement.is_empty() {
                unit.movement = unit.movement.with_whole_bonus(delta);
            }
            unit.movement_start = unit
                .movement_start
                .map(|allowance| allowance.with_whole_bonus(delta));
        }
    }
}
pub(super) fn reconcile_emergency_movement_grants(game: &mut Game, previous: Vec<(UnitId, i32)>) {
    let current: BTreeMap<_, _> = emergency_movement_grants(game).into_iter().collect();
    for (id, before) in previous {
        let Some(after) = current.get(&id) else {
            continue;
        };
        let delta = *after - before;
        if delta != 0
            && let Some(unit) = game.units.get_mut(id)
        {
            unit.movement = unit.movement.with_whole_bonus(delta);
            unit.movement_start = unit
                .movement_start
                .map(|allowance| allowance.with_whole_bonus(delta));
        }
    }
}
