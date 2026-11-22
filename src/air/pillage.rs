//! Strategic bombing uses public physical targets and automatic air interception.
use super::decision::Facts;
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

    fn plot(&self, facts: Facts<'_>) -> Option<PlotId> {
        match self {
            Self::Improvement(plot) => Some(*plot),
            Self::District(id) | Self::Building { district: id, .. } => {
                facts.visible_district(*id).map(|district| district.plot)
            }
        }
    }
}

enum Buildings<'a> {
    Snapshot(&'a BTreeSet<Key>),
    Borrowed(&'a BuildingInventory),
}

impl Buildings<'_> {
    fn keys(&self) -> impl Iterator<Item = &Key> {
        let snapshot = match self {
            Self::Snapshot(buildings) => Some(buildings.iter()),
            Self::Borrowed(_) => None,
        };
        let borrowed = match self {
            Self::Snapshot(_) => None,
            Self::Borrowed(buildings) => Some(buildings.unpillaged()),
        };
        snapshot
            .into_iter()
            .flatten()
            .chain(borrowed.into_iter().flatten())
    }
}

struct TargetPlot<'a> {
    tile: &'a Plot,
    district: Option<(
        DistrictId,
        super::decision::VisibleDistrict<'a>,
        Buildings<'a>,
    )>,
}

impl<'a> TargetPlot<'a> {
    fn new(rules: &Ruleset, facts: Facts<'a>, unit: UnitId, plot: PlotId) -> Option<Self> {
        let tile = facts.visible_tile(plot)?;
        if !tile.owner.is_some_and(|owner| facts.at_war(owner))
            || facts.any_unit_at(rules, plot, |unit| is_land(rules, unit.kind))
        {
            return None;
        }
        let district = tile.district.and_then(|id| {
            let district = facts
                .visible_district(id)
                .filter(|district| district.plot == plot)?;
            let buildings = match facts {
                Facts::Snapshot(o) => Buildings::Snapshot(
                    o.domains
                        .tactics
                        .as_ref()?
                        .local_pillage_buildings
                        .get(&plot)?,
                ),
                Facts::Borrowed {
                    game,
                    actor,
                    player,
                    ..
                } => {
                    let (building_district, buildings) =
                        crate::tactics::pillage::bombing_buildings(
                            rules, game, actor, player, unit, plot,
                        )?;
                    if building_district != id {
                        return None;
                    }
                    Buildings::Borrowed(buildings)
                }
            };
            Some((id, district, buildings))
        });
        Some(Self { tile, district })
    }

    fn allows(&self, rules: &Ruleset, target: &BombingTarget) -> bool {
        match target {
            BombingTarget::Improvement(_) => {
                crate::tactics::pillage::improvement_target_allowed(rules, self.tile)
            }
            BombingTarget::District(id) | BombingTarget::Building { district: id, .. } => self
                .district
                .as_ref()
                .is_some_and(|(district_id, district, buildings)| {
                    district_id == id
                        && crate::tactics::pillage::district_target_allowed(
                            rules,
                            district.kind,
                            district.construction,
                            district.pillaged,
                            buildings.keys().map(String::as_str),
                            &target.infrastructure(),
                        )
                }),
        }
    }
}

fn is_land(rules: &Ruleset, kind: &str) -> bool {
    rules
        .units
        .get(kind)
        .is_some_and(|d| d.domain == Domain::Land)
}

struct Bomber {
    from: PlotId,
    range: u32,
}

impl Bomber {
    fn ready(rules: &Ruleset, facts: Facts<'_>, id: UnitId) -> Option<Self> {
        let unit = facts.owned_unit(id)?;
        let definition = rules.units.get(unit.kind.as_str())?;
        (facts.alive()
            && unit.hp > 0
            && !unit.movement.is_empty()
            && unit.attacks_remaining > 0
            && definition.class == UnitClass::AirBomber
            && facts.aircraft(id).is_some())
        .then(|| Self {
            from: unit.plot,
            range: facts.range(rules, id, definition.range),
        })
    }

    fn reaches(&self, facts: Facts<'_>, plot: PlotId) -> bool {
        facts
            .distance(self.from, plot)
            .is_some_and(|distance| distance <= self.range)
    }
}

pub(super) fn assess(
    rules: &Ruleset,
    facts: Facts<'_>,
    unit: UnitId,
    target: &BombingTarget,
) -> Result<PlotId, &'static str> {
    let bomber = Bomber::ready(rules, facts, unit)
        .ok_or("strategic bombing requires a ready based bomber")?;
    let plot = target
        .plot(facts)
        .ok_or("unknown strategic bombing target")?;
    if !bomber.reaches(facts, plot)
        || !TargetPlot::new(rules, facts, unit, plot).is_some_and(|site| site.allows(rules, target))
    {
        return Err(
            "strategic bombing requires exposed visible hostile infrastructure in range without a land occupant",
        );
    }
    Ok(plot)
}

pub(super) fn for_unit(rules: &Ruleset, facts: Facts<'_>, unit: UnitId) -> Vec<Command> {
    let Some(bomber) = Bomber::ready(rules, facts, unit) else {
        return Vec::new();
    };
    let mut commands = Vec::new();
    for &plot in facts.visible_plots() {
        if !bomber.reaches(facts, plot) {
            continue;
        }
        let Some(site) = TargetPlot::new(rules, facts, unit, plot) else {
            continue;
        };
        let mut offer = |target| {
            if site.allows(rules, &target) {
                commands.push(Command::Pillage { unit, target });
            }
        };
        offer(BombingTarget::Improvement(plot));
        if let Some((district, _, buildings)) = &site.district {
            offer(BombingTarget::District(*district));
            for building in buildings.keys() {
                offer(BombingTarget::Building {
                    district: *district,
                    building: building.clone(),
                });
            }
        }
    }
    commands
}

pub(super) fn action_options(rules: &Ruleset, o: &Observation) -> Vec<Command> {
    o.air
        .aircraft
        .keys()
        .flat_map(|&id| for_unit(rules, Facts::Snapshot(o), id))
        .collect()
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
    let facts = Facts::borrowed(game, actor, false).ok_or("unknown player")?;
    let plot = assess(rules, facts, unit, &target)?;
    let blocked = game
        .units
        .iter()
        .any(|(_, u)| u.plot == plot && is_land(rules, &u.kind));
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
