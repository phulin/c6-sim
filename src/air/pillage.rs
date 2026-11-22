//! Strategic bombing uses public physical targets and automatic air interception.
use super::*;
use crate::{tactics::PillageTarget, visibility::Observation};

/// Exact infrastructure selected by the external policy. Routes and units are excluded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BombingTarget {
    Improvement(PlotId),
    District(DistrictId),
    Building { district: DistrictId, building: Key },
}

impl BombingTarget {
    fn infrastructure(&self) -> PillageTarget {
        match self {
            Self::Improvement(_) => PillageTarget::Improvement,
            Self::District(_) => PillageTarget::District,
            Self::Building { building, .. } => PillageTarget::Building(building.clone()),
        }
    }

    fn plot(&self, o: &Observation) -> Option<PlotId> {
        match self {
            Self::Improvement(plot) => Some(*plot),
            Self::District(id) | Self::Building { district: id, .. } => o
                .domains
                .tactics
                .as_ref()?
                .visible_districts
                .get(id)
                .map(|d| d.plot),
        }
    }
}

fn occupied_known(rules: &Ruleset, o: &Observation, plot: PlotId) -> bool {
    o.units.iter().any(|(_, u)| {
        u.plot == plot
            && rules
                .units
                .get(&u.kind)
                .is_some_and(|d| d.domain == Domain::Land)
    })
}

fn target_allowed(rules: &Ruleset, o: &Observation, target: &BombingTarget) -> bool {
    let Some(plot) = target.plot(o) else {
        return false;
    };
    let Some(tile) = o.known_tiles.get(&plot) else {
        return false;
    };
    if !o.visible.contains(&plot)
        || !tile
            .owner
            .is_some_and(|owner| o.known_players.get(&owner).is_some_and(|p| p.at_war))
        || occupied_known(rules, o, plot)
    {
        return false;
    }
    match target {
        BombingTarget::Improvement(_) => {
            crate::tactics::pillage::improvement_target_allowed(rules, tile)
        }
        BombingTarget::District(id) | BombingTarget::Building { district: id, .. } => {
            let Some(tactics) = &o.domains.tactics else {
                return false;
            };
            let Some(district) = tactics.visible_districts.get(id) else {
                return false;
            };
            let Some(buildings) = tactics.local_pillage_buildings.get(&plot) else {
                return false;
            };
            tile.district == Some(*id)
                && crate::tactics::pillage::district_target_allowed(
                    rules,
                    &district.kind,
                    district.construction,
                    district.pillaged,
                    buildings.iter().map(String::as_str),
                    &target.infrastructure(),
                )
        }
    }
}

fn ready_observed<'a>(rules: &Ruleset, o: &'a Observation, id: UnitId) -> Option<&'a Unit> {
    let unit = o
        .units
        .iter()
        .find(|(other, _)| *other == id)?
        .1
        .owned
        .as_ref()?;
    (o.player.alive
        && unit.owner == o.player_id
        && unit.hp > 0
        && !unit.movement.is_empty()
        && unit.attacks_remaining > 0
        && rules
            .units
            .get(unit.kind.as_str())
            .is_some_and(|d| d.class == UnitClass::AirBomber)
        && o.air.aircraft.contains_key(&id))
    .then_some(unit)
}

fn assess(
    rules: &Ruleset,
    o: &Observation,
    unit: UnitId,
    target: &BombingTarget,
) -> Result<PlotId, String> {
    let bomber =
        ready_observed(rules, o, unit).ok_or("strategic bombing requires a ready based bomber")?;
    let plot = target.plot(o).ok_or("unknown strategic bombing target")?;
    let range = o
        .owned_unit_stats
        .get(&unit)
        .map_or(rules.units[bomber.kind.as_str()].range, |s| s.range);
    if !target_allowed(rules, o, target)
        || !crate::action_space::distance(o, bomber.plot, plot).is_some_and(|n| n <= range)
    {
        return Err("strategic bombing requires exposed visible hostile infrastructure in range without a land occupant".into());
    }
    Ok(plot)
}

pub(super) fn action_options(rules: &Ruleset, o: &Observation) -> Vec<Command> {
    let mut targets = Vec::new();
    for (&plot, tile) in &o.known_tiles {
        targets.push(BombingTarget::Improvement(plot));
        if let Some(district) = tile.district {
            targets.push(BombingTarget::District(district));
            if let Some(buildings) = o
                .domains
                .tactics
                .as_ref()
                .and_then(|t| t.local_pillage_buildings.get(&plot))
            {
                targets.extend(buildings.iter().map(|building| BombingTarget::Building {
                    district,
                    building: building.clone(),
                }));
            }
        }
    }
    targets.retain(|target| target_allowed(rules, o, target));
    let mut commands = Vec::new();
    for (unit, _) in &o.units {
        if ready_observed(rules, o, *unit).is_none() {
            continue;
        }
        for target in &targets {
            if assess(rules, o, *unit, target).is_ok() {
                commands.push(Command::Pillage {
                    unit: *unit,
                    target: target.clone(),
                });
            }
        }
    }
    commands
}

/// A single-use order admitted using the actor's observation. Hidden land
/// occupants determine the committed result, never admission or offered choices.
pub(crate) struct Plan {
    actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
    target: BombingTarget,
    blocked: bool,
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    target: BombingTarget,
) -> Result<Plan, String> {
    let o = crate::visibility::observe_with_rules(rules, game, actor)?;
    let plot = assess(rules, &o, unit, &target)?;
    let blocked = game.units.iter().any(|(_, u)| {
        u.plot == plot
            && rules
                .units
                .get(u.kind.as_str())
                .is_some_and(|d| d.domain == Domain::Land)
    });
    Ok(Plan {
        actor,
        unit,
        plot,
        target,
        blocked,
    })
}

pub(crate) fn apply_prepared(rules: &Ruleset, game: &mut Game, plan: Plan) -> Vec<String> {
    let Plan {
        actor,
        unit,
        plot,
        target,
        blocked,
    } = plan;
    let bomber = game.units.get_mut(unit).expect("prepared bomber");
    super::retain_legacy_recovery_after_activity(bomber);
    bomber.attacks_remaining -= 1;
    bomber.mark_attack();
    bomber.movement = crate::MovementPoints::ZERO;
    let mut events = Vec::new();
    if blocked {
        events.push("Strategic bombing aborted: target unavailable".into());
        return events;
    }
    research_boosts::record(
        game,
        actor,
        ResearchEvent::Occurred(Historical::AircraftUsedInCombat),
    );
    intercept(rules, game, actor, unit, plot, None, &mut events);
    if game
        .units
        .get(unit)
        .is_some_and(|u| u.hp > 0 && (u.hp >= 50 || u.promotions.contains("superfortress")))
    {
        crate::tactics::damage_infrastructure(rules, game, plot, &target.infrastructure());
        events.push("Strategic bombing pillaged infrastructure without plunder".into());
    } else {
        events.push("Strategic bombing failed: bomber destroyed or below half health".into());
    }
    events.extend(reconcile(rules, game));
    events
}
