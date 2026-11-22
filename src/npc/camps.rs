use super::*;
use crate::{
    hex::Hex,
    model::Terrain,
    rules::{AttackMode, Domain, Ruleset, UnitAcquisition, UnitClass, UnitDef},
    setup::GameDifficulty,
};

const PEACEFUL_INTERVAL: u32 = 15;
const RECOVERY_TURNS: u32 = 10;
const HORSE_RADIUS: i32 = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum RaidSlot {
    Melee,
    Ranged,
}

struct RaidSchedule {
    slots: &'static [RaidSlot],
    interval: u32,
}

impl RaidSchedule {
    fn for_camp(game: &Game, kind: CampKind) -> Self {
        use GameDifficulty::*;
        use RaidSlot::*;
        let level = game
            .world
            .difficulty
            .map_or(Prince, |settings| settings.level);
        let (slots, interval): (&[RaidSlot], u32) = match level {
            Settler | Chieftain if kind == CampKind::Horse => (&[Melee], 2),
            Settler | Chieftain => (&[Melee, Melee], 2),
            Warlord | Prince | King | Emperor => (&[Melee, Ranged, Melee], 2),
            Immortal | Deity => (&[Melee, Ranged, Melee, Ranged, Melee], 1),
        };
        Self { slots, interval }
    }

    fn next_slot(&self, remaining: u8) -> RaidSlot {
        self.slots
            .iter()
            .rev()
            .nth(usize::from(remaining.saturating_sub(1)))
            .copied()
            .unwrap_or_else(|| {
                // Carried-forward raid records can have more slots pending.
                // Use the old alternation for the excess before the scheduled tail.
                if remaining.is_multiple_of(2) {
                    RaidSlot::Ranged
                } else {
                    RaidSlot::Melee
                }
            })
    }
}

pub(super) fn open_land(game: &Game, plot: PlotId) -> bool {
    game.board.get(plot).is_some_and(|p| {
        crate::query::is_passable_land(p)
            && p.owner.is_none()
            && p.resource.is_none()
            && p.city.is_none()
            && p.district.is_none()
            && p.improvement.is_none()
            && p.wonder.is_none()
            && crate::geography::natural_wonder_at(game, plot).is_none()
            && !game.world.camps.contains_key(&plot)
            && !game.systems.npc.villages.contains(&plot)
            && !crate::environment::has_meteor_site(game, plot)
    })
}

fn classify(game: &Game, plot: PlotId) -> CampKind {
    if game.board.neighbors(plot).iter().any(|p| {
        game.board
            .get(*p)
            .is_some_and(|t| t.terrain == Terrain::Coast && crate::query::is_navigable_water(t))
    }) {
        CampKind::Naval
    } else if nearby_horses(game, plot) {
        CampKind::Horse
    } else {
        CampKind::Land
    }
}

fn nearby_horses(game: &Game, plot: PlotId) -> bool {
    let Some(center) = game.board.hex(plot) else {
        return false;
    };
    let geometry = game.board.geometry();
    (-HORSE_RADIUS..=HORSE_RADIUS).any(|dq| {
        ((-HORSE_RADIUS).max(-dq - HORSE_RADIUS)..=HORSE_RADIUS.min(-dq + HORSE_RADIUS)).any(|dr| {
            geometry
                .id_at(Hex {
                    q: center.q + dq,
                    r: center.r + dr,
                })
                .and_then(|p| game.board.get(p))
                .is_some_and(|p| {
                    p.resource.as_deref() == Some("horses") && crate::query::is_passable_land(p)
                })
        })
    })
}

/// Insert the outpost. Initial defenders and scouts use the shared round spawner.
pub fn place_camp(game: &mut Game, plot: PlotId) -> Result<(), String> {
    if barbarian(game).is_none()
        || !open_land(game, plot)
        || game.units.iter().any(|(_, u)| u.plot == plot)
    {
        return Err("invalid barbarian outpost location".into());
    }
    game.world.camps.insert(
        plot,
        Camp {
            kind: classify(game, plot),
            next_spawn_turn: game.turn.saturating_add(PEACEFUL_INTERVAL),
            ..Camp::default()
        },
    );
    Ok(())
}

fn unit_for(
    rules: &Ruleset,
    game: &Game,
    kind: CampKind,
    role: Role,
    ranged: bool,
) -> Option<String> {
    use UnitClass::*;
    let mounted_baseline = if kind == CampKind::Horse && matches!(role, Role::Raider { .. }) {
        let (key, mode) = if ranged {
            (BARBARIAN_HORSE_ARCHER, AttackMode::Ranged)
        } else {
            (BARBARIAN_HORSEMAN, AttackMode::Melee)
        };
        rules
            .units
            .get(key)
            .filter(|d| d.domain == Domain::Land && d.attack_modes.contains(&mode))
            .map(|_| key)
    } else {
        None
    };
    let (classes, baseline, fallback): (&[_], &str, Option<&str>) = match (kind, role, ranged) {
        (_, Role::Guardian, _) => (&[AntiCavalry], "spearman", Some("warrior")),
        (CampKind::Naval, Role::Scout { .. }, _) => (&[NavalMelee], "galley", None),
        (_, Role::Scout { .. }, _) => (&[Recon], "scout", None),
        (CampKind::Naval, Role::Raider { .. }, true) => (&[NavalRanged], "", Some("galley")),
        (CampKind::Naval, Role::Raider { .. }, false) => {
            (&[NavalMelee, NavalRaider], "galley", None)
        }
        (CampKind::Horse, Role::Raider { .. }, false) => (
            &[LightCavalry, HeavyCavalry],
            mounted_baseline.unwrap_or("heavy_chariot"),
            Some("warrior"),
        ),
        (CampKind::Horse, Role::Raider { .. }, true) if mounted_baseline.is_some() => {
            (&[Recon], BARBARIAN_HORSE_ARCHER, None)
        }
        (_, Role::Raider { .. }, true) => (&[Ranged], "slinger", None),
        (_, Role::Raider { .. }, false) => (&[Melee], "warrior", None),
    };
    let ordinary_unit = |key: &str, def: &UnitDef| {
        def.acquisition == UnitAcquisition::Trainable && !rules.unique_content.contains_key(key)
    };
    let majors: Vec<_> = game
        .players
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        .map(|(_, p)| p)
        .collect();
    // Public references give different tech thresholds. Use any living major for
    // naval designs and at least half of living majors for other designs.
    let required = if kind == CampKind::Naval {
        1
    } else {
        majors.len().div_ceil(2).max(1)
    };
    let mobile_ranged = baseline == BARBARIAN_HORSE_ARCHER;
    rules
        .units
        .iter()
        .filter(|(key, d)| {
            let specialist = mounted_baseline == Some(key.as_str());
            // The mobile ranged slot starts with the Horse Archer and admits
            // ranged Recon units such as Skirmishers as their techs unlock.
            (classes.contains(&d.class) || (mobile_ranged && specialist))
                && (!mobile_ranged
                    || (d.domain == Domain::Land && d.attack_modes.contains(&AttackMode::Ranged)))
                && (specialist || ordinary_unit(key, d))
                && (key.as_str() == baseline
                    || (d.requirements.technology.as_ref().is_none_or(|tech| {
                        majors
                            .iter()
                            .filter(|p| p.technologies.contains(tech))
                            .count()
                            >= required
                    }) && d.requirements.civic.as_ref().is_none_or(|civic| {
                        majors.iter().filter(|p| p.civics.contains(civic)).count() >= required
                    }) && d.requirements.resource.as_ref().is_none_or(|resource| {
                        game.board
                            .plots
                            .iter()
                            .any(|p| p.resource.as_ref() == Some(resource))
                    })))
        })
        .max_by_key(|(key, d)| (d.era, d.melee.max(d.ranged), std::cmp::Reverse(*key)))
        .map(|(key, _)| key.clone())
        .or_else(|| {
            let key = fallback?;
            ordinary_unit(key, rules.units.get(key)?).then(|| key.to_owned())
        })
}

fn spawn(
    rules: &Ruleset,
    game: &mut Game,
    home: PlotId,
    owner: PlayerId,
    kind: CampKind,
    role: Role,
    ranged: bool,
) -> Option<UnitId> {
    let key = unit_for(rules, game, kind, role, ranged)?;
    let domain = rules.units[&key].domain;
    let plot = std::iter::once(home)
        .chain(game.board.neighbors(home))
        .find(|p| {
            (if role == Role::Guardian {
                *p == home
            } else {
                *p != home
            }) && game.board.get(*p).is_some_and(|t| {
                t.owner.is_none()
                    && t.city.is_none()
                    && crate::geography::natural_wonder_at(game, *p).is_none()
                    && match domain {
                        Domain::Land => crate::query::is_passable_land(t),
                        Domain::Sea => {
                            t.terrain == Terrain::Coast && crate::query::is_navigable_water(t)
                        }
                        Domain::Air => false,
                    }
            }) && !game.units.iter().any(|(_, u)| u.plot == *p)
        })?;
    let id = crate::engine::create_unit(rules, game, owner, &key, plot);
    if role == Role::Guardian && rules.units[&key].can_fortify {
        game.units.get_mut(id).unwrap().fortified = true;
    }
    game.systems.npc.units.insert(id, CampUnit { home, role });
    Some(id)
}

fn maintain_camp(rules: &Ruleset, game: &mut Game, owner: PlayerId, home: PlotId, kind: CampKind) {
    for role in [Role::Guardian, Role::Scout { report: None }] {
        if !game.systems.npc.units.values().any(|m| {
            m.home == home && std::mem::discriminant(&m.role) == std::mem::discriminant(&role)
        }) {
            spawn(rules, game, home, owner, kind, role, false);
        }
    }
}

/// A scout's own line of sight records the city. The scout must return to its home
/// neighborhood after scouting, including when the outpost is guarded or on land.
pub fn on_unit_enter(rules: &Ruleset, game: &mut Game, id: UnitId) {
    if let Some(unit) = game.units.get(id) {
        on_unit_enter_at(rules, game, id, unit.plot);
    }
}

pub(crate) fn on_unit_enter_at(rules: &Ruleset, game: &mut Game, id: UnitId, position: PlotId) {
    let Some(CampUnit {
        home,
        role: Role::Scout { report },
    }) = game.systems.npc.units.get(&id).cloned()
    else {
        return;
    };
    let Some(unit) = game.units.get(id) else {
        return;
    };
    let Some(camp) = game.world.camps.get(&home) else {
        return;
    };
    if !matches!(camp.phase, CampPhase::Scouting) {
        return;
    }
    let owner = unit.owner;
    let Some(distance) = game.board.distance(position, home) else {
        return;
    };
    let report = report.filter(|city| game.cities.get(city.city).is_some_and(|c| c.owner != owner));
    if distance <= 1 {
        if let Some(target) = report {
            let remaining = RaidSchedule::for_camp(game, camp.kind).slots.len() as u8;
            let camp = game.world.camps.get_mut(&home).unwrap();
            camp.phase = CampPhase::Raiding { target, remaining };
            camp.next_spawn_turn = game.turn.saturating_add(1);
        }
        game.systems.npc.units.get_mut(&id).unwrap().role = Role::Scout { report: None };
        return;
    }
    let Some(sight) = crate::query::unit_sight_range(rules, game, id) else {
        return;
    };
    let ignore_woods = crate::tactics::has(game, id, "sentry");
    let target = report.or_else(|| {
        game.cities
            .iter()
            .filter(|(_, c)| c.owner != owner)
            .filter_map(|(id, c)| {
                let distance = game.board.distance(position, c.plot)?;
                (distance <= sight
                    && crate::geography::line_of_sight_with_woods(
                        game,
                        position,
                        c.plot,
                        ignore_woods,
                    ))
                .then_some((distance, id, c.plot))
            })
            .min()
            .map(|(_, city, plot)| RaidTarget { city, plot })
    });
    game.systems.npc.units.get_mut(&id).unwrap().role = Role::Scout { report: target };
}

/// Dispersal and neutral removal both stop spawns and release surviving units
/// from camp assignments. The caller owns any dispersal reward.
pub fn remove_camp(game: &mut Game, plot: PlotId) -> bool {
    remove_camp_with_clearer(game, plot, None)
}

/// The complete clearing producer: remove, reward, update religion and historical
/// research inputs, then queue the clearing fact. Keep this FIFO order identical
/// to the entry/coastal producer; quests resolve in the later event dispatch.
pub(crate) fn clear_camp(game: &mut Game, plot: PlotId, actor: PlayerId, unit: UnitId) -> bool {
    if !remove_camp_with_clearer(game, plot, Some(actor)) {
        return false;
    }
    let actor_era = game.players.get(actor).unwrap().era;
    let gold = crate::setup::game_difficulty::camp_gold(game, actor);
    game.players
        .get_mut(actor)
        .unwrap()
        .add_generated_gold(gold);
    game.units.get_mut(unit).unwrap().mark_activity();
    game.units.get_mut(unit).unwrap().movement = crate::MovementPoints::ZERO;
    crate::religion::on_barbarian_camp_cleared(game, actor, unit);
    crate::research_boosts::record(
        game,
        actor,
        crate::research_boosts::Event::Occurred(crate::research_boosts::Historical::CampCleared),
    );
    crate::engine::emit_game_event(
        game,
        crate::engine::GameEvent::OutpostCleared {
            actor,
            actor_era: Some(actor_era),
            plot,
            unit,
        },
    );
    true
}

fn remove_camp_with_clearer(game: &mut Game, plot: PlotId, clearer: Option<PlayerId>) -> bool {
    if game.world.camps.remove(&plot).is_none() {
        return false;
    }
    crate::diplomacy::invalidate_outpost_quests(game, plot, clearer);
    game.systems.npc.units.retain(|_, m| m.home != plot);
    true
}

fn advance_camp(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    plot: PlotId,
    events: &mut Vec<String>,
) {
    let mut camp = game.world.camps[&plot].clone();
    maintain_camp(rules, game, owner, plot, camp.kind);
    if let CampPhase::Recovering { until } = camp.phase
        && game.turn >= until
    {
        camp.phase = CampPhase::Scouting;
        camp.next_spawn_turn = game.turn.saturating_add(PEACEFUL_INTERVAL);
    }
    if game.turn >= camp.next_spawn_turn {
        let recover = CampPhase::Recovering {
            until: game.turn.saturating_add(RECOVERY_TURNS),
        };
        match camp.phase {
            CampPhase::Raiding { target, remaining } => {
                let schedule = RaidSchedule::for_camp(game, camp.kind);
                if game
                    .cities
                    .get(target.city)
                    .is_none_or(|c| c.owner == owner)
                {
                    camp.phase = recover;
                } else if spawn(
                    rules,
                    game,
                    plot,
                    owner,
                    camp.kind,
                    Role::Raider {
                        target: Some(target),
                    },
                    schedule.next_slot(remaining) == RaidSlot::Ranged,
                )
                .is_some()
                {
                    camp.phase = if remaining <= 1 {
                        camp.next_spawn_turn = game.turn.saturating_add(1);
                        recover
                    } else {
                        camp.next_spawn_turn = game.turn.saturating_add(schedule.interval);
                        CampPhase::Raiding {
                            target,
                            remaining: remaining - 1,
                        }
                    };
                    events.push("A barbarian outpost raised a raider".into());
                }
            }
            CampPhase::Scouting => {
                let roaming_unit_exists = game.systems.npc.units.values().any(|mission| {
                    mission.home == plot && mission.role == (Role::Raider { target: None })
                });
                if !roaming_unit_exists
                    && spawn(
                        rules,
                        game,
                        plot,
                        owner,
                        camp.kind,
                        Role::Raider { target: None },
                        false,
                    )
                    .is_some()
                {
                    events.push("A barbarian outpost raised a roaming unit".into());
                }
                camp.next_spawn_turn = game.turn.saturating_add(PEACEFUL_INTERVAL);
            }
            CampPhase::Recovering { .. } => {}
        }
    }
    game.world.camps.insert(plot, camp);
}

/// Approximate standard-mode schedules, independent of NPC action selection.
pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    super::reconcile(game);
    let Some(owner) = barbarian(game) else {
        return vec![];
    };
    let mut events = vec![];
    let camps: Vec<_> = game.world.camps.keys().copied().collect();
    for plot in camps {
        advance_camp(rules, game, owner, plot, &mut events);
    }
    // Stationary scouts can discover newly founded cities without issuing a move.
    let units: Vec<_> = game.systems.npc.units.keys().copied().collect();
    for id in units {
        on_unit_enter(rules, game, id);
    }
    if game.systems.npc.spawn_new_camps {
        respawn(rules, game, owner);
    }
    super::partisans::advance_amenity_rebels(rules, game, owner, &mut events);
    events
}

fn respawn(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    let limit = game
        .players
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        .count()
        * 3;
    if game.world.camps.len() >= limit {
        return;
    }
    let occupied: BTreeSet<_> = game.units.iter().map(|(_, u)| u.plot).collect();
    let candidates: Vec<_> = game
        .board
        .ids()
        .filter(|plot| {
            open_land(game, *plot)
                && !occupied.contains(plot)
                && !game
                    .players
                    .iter()
                    .any(|(_, p)| p.kind != PlayerKind::Barbarian && p.visible.contains(plot))
                && game
                    .world
                    .camps
                    .keys()
                    .all(|home| game.board.distance(*home, *plot).is_some_and(|d| d >= 7))
                && game
                    .cities
                    .iter()
                    .all(|(_, c)| game.board.distance(c.plot, *plot).is_some_and(|d| d >= 4))
        })
        .collect();
    if candidates.is_empty() || game.rng.gameplay.below(2) != Some(0) {
        return;
    }
    let index = game.rng.gameplay.below(candidates.len() as u32).unwrap() as usize;
    let plot = candidates[index];
    place_camp(game, plot).expect("preflighted outpost");
    maintain_camp(rules, game, owner, plot, game.world.camps[&plot].kind);
}

/// Seed both map features using the map RNG. Later outposts use gameplay RNG.
pub fn seed_map(
    rules: &Ruleset,
    game: &mut Game,
    starts: &[PlotId],
    majors: usize,
    villages: bool,
) {
    if !villages && barbarian(game).is_none() {
        return;
    }
    let mut plots: Vec<_> = game
        .board
        .ids()
        .filter(|plot| {
            open_land(game, *plot)
                && starts
                    .iter()
                    .all(|s| game.board.distance(*s, *plot).is_some_and(|d| d >= 3))
        })
        .collect();
    for last in (1..plots.len()).rev() {
        let next = game.rng.map.below(last as u32 + 1).unwrap() as usize;
        plots.swap(last, next);
    }
    if villages {
        for &plot in &plots {
            if game.systems.npc.villages.len() >= majors * 2 {
                break;
            }
            if game
                .systems
                .npc
                .villages
                .iter()
                .all(|v| game.board.distance(*v, plot).is_some_and(|d| d >= 4))
            {
                super::place_village(game, plot).expect("preflighted tribal village");
            }
        }
    }
    let Some(owner) = barbarian(game) else { return };
    game.systems.npc.spawn_new_camps = true;
    for plot in plots {
        if game.world.camps.len() >= majors {
            break;
        }
        if starts
            .iter()
            .all(|s| game.board.distance(*s, plot).is_some_and(|d| d >= 5))
            && game
                .world
                .camps
                .keys()
                .all(|camp| game.board.distance(*camp, plot).is_some_and(|d| d >= 6))
            && place_camp(game, plot).is_ok()
        {
            maintain_camp(rules, game, owner, plot, game.world.camps[&plot].kind);
        }
    }
}
