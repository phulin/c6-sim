use super::*;
use crate::{
    environment::HazardMetadata,
    hex::Hex,
    model::{Plot, Terrain},
    rules::{AttackMode, Domain, Ruleset, UnitAcquisition, UnitClass, UnitDef},
    setup::GameDifficulty,
};

const PEACEFUL_INTERVAL: u32 = 15;
const RECOVERY_TURNS: u32 = 10;
const AUTHORED_HORSE_RADIUS: i32 = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum RaidSlot {
    Primary,
    Secondary,
}

#[derive(Clone, Copy)]
enum SpawnUnit {
    Initial,
    Peaceful,
    LegacyRaid(RaidSlot),
    Raid(RaidSlot),
}

struct RaidRoster {
    primary: u8,
    secondary: u8,
    interval: u32,
}

impl RaidRoster {
    fn for_target(game: &Game, target: RaidTarget) -> Self {
        use GameDifficulty::*;
        let (primary, secondary, interval) = match Self::target_difficulty(game, target) {
            Settler | Chieftain => (1, 0, 2),
            Warlord | Prince | King | Emperor => (2, 1, 2),
            Immortal | Deity => (3, 2, 1),
        };
        let interval = (interval * crate::environment::speed_percent(game) / 100).max(1);
        Self {
            primary,
            secondary,
            interval,
        }
    }

    fn target_difficulty(game: &Game, target: RaidTarget) -> GameDifficulty {
        game.cities
            .get(target.city)
            .and_then(|city| game.players.get(city.owner))
            // The simulator currently has one configured handicap for the map.
            .and(game.world.difficulty)
            .map_or(GameDifficulty::Prince, |settings| settings.level)
    }

    fn start(mut self, rules: &Ruleset, game: &mut Game, home: PlotId, target: RaidTarget) {
        let camp = &game.world.camps[&home];
        let owner = super::barbarian(game);
        for (&id, mission) in &mut game.systems.npc.units {
            if self.primary == 0 && self.secondary == 0 {
                break;
            }
            if mission.home != home
                || matches!(
                    mission.role,
                    Role::Guardian | Role::Scout { report: Some(_) }
                )
            {
                continue;
            }
            let Some(unit) = game
                .units
                .get(id)
                .filter(|u| u.hp > 0 && Some(u.owner) == owner)
            else {
                continue;
            };
            let Some(def) = rules.units.get(unit.kind.as_str()) else {
                continue;
            };
            let remaining = match raid_slot(camp.kind, &unit.kind, def) {
                Some(RaidSlot::Primary) => &mut self.primary,
                Some(RaidSlot::Secondary) => &mut self.secondary,
                None => continue,
            };
            if *remaining > 0 {
                *remaining -= 1;
                mission.role = Role::Raider {
                    target: Some(target),
                };
            }
        }

        let camp = game.world.camps.get_mut(&home).unwrap();
        let remaining = self.primary + self.secondary;
        if remaining == 0 {
            camp.phase = CampPhase::Recovering {
                until: game.turn.saturating_add(RECOVERY_TURNS),
            };
            return;
        }
        let elapsed_from = camp.next_spawn_turn.saturating_sub(PEACEFUL_INTERVAL);
        camp.next_spawn_turn = elapsed_from.saturating_add(self.interval);
        camp.raid_roster = Some(RaidRosterState {
            secondary_remaining: self.secondary,
            spawn_interval: self.interval,
        });
        camp.phase = CampPhase::Raiding { target, remaining };
    }
}

pub(super) fn start_reported_raid(
    rules: &Ruleset,
    game: &mut Game,
    home: PlotId,
    target: RaidTarget,
) {
    RaidRoster::for_target(game, target).start(rules, game, home, target);
}

fn raid_slot(kind: CampKind, key: &str, def: &UnitDef) -> Option<RaidSlot> {
    use {CampKind::*, RaidSlot::*, UnitClass::*};
    match (kind, def.class) {
        (Land, Melee) | (Horse, LightCavalry) | (Naval, NavalMelee) => Some(Primary),
        (Land, Ranged) | (Naval, NavalRanged) => Some(Secondary),
        (Horse, _)
            if (key == BARBARIAN_HORSE_ARCHER || def.class == Recon)
                && def.domain == Domain::Land
                && def.attack_modes.contains(&AttackMode::Ranged) =>
        {
            Some(Secondary)
        }
        _ => None,
    }
}

fn legacy_raid_spawn(game: &Game, kind: CampKind, remaining: u8) -> (RaidSlot, u32) {
    use {GameDifficulty::*, RaidSlot::*};
    let level = game
        .world
        .difficulty
        .map_or(Prince, |settings| settings.level);
    let (slots, interval): (&[RaidSlot], _) = match level {
        Settler | Chieftain if kind == CampKind::Horse => (&[Primary], 2),
        Settler | Chieftain => (&[Primary, Primary], 2),
        Warlord | Prince | King | Emperor => (&[Primary, Secondary, Primary], 2),
        Immortal | Deity => (&[Primary, Secondary, Primary, Secondary, Primary], 1),
    };
    let slot = slots
        .iter()
        .rev()
        .nth(usize::from(remaining.saturating_sub(1)))
        .copied()
        .unwrap_or(if remaining.is_multiple_of(2) {
            Secondary
        } else {
            Primary
        });
    (slot, interval)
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

pub(super) fn open_outpost_site(game: &Game, plot: PlotId) -> bool {
    open_land(game, plot)
        && !game
            .systems
            .environment
            .hazards
            .get(&plot)
            .is_some_and(HazardMetadata::coastal_flooded)
}

fn classify_authored(game: &Game, plot: PlotId) -> CampKind {
    if game.board.neighbors(plot).iter().any(|p| {
        game.board
            .get(*p)
            .is_some_and(|t| t.terrain == Terrain::Coast && crate::query::is_navigable_water(t))
    }) {
        CampKind::Naval
    } else if nearby_horses(
        game,
        plot,
        AUTHORED_HORSE_RADIUS,
        crate::query::is_passable_land,
    ) {
        CampKind::Horse
    } else {
        CampKind::Land
    }
}

pub(super) fn nearby_horses(
    game: &Game,
    plot: PlotId,
    radius: i32,
    allowed: impl Fn(&Plot) -> bool,
) -> bool {
    let Some(center) = game.board.hex(plot) else {
        return false;
    };
    let geometry = game.board.geometry();
    (-radius..=radius).any(|dq| {
        ((-radius).max(-dq - radius)..=radius.min(-dq + radius)).any(|dr| {
            geometry
                .id_at(Hex {
                    q: center.q + dq,
                    r: center.r + dr,
                })
                .and_then(|p| game.board.get(p))
                .is_some_and(|p| p.resource.as_deref() == Some("horses") && allowed(p))
        })
    })
}

/// Insert an authored outpost. Its initial units use the round spawner.
pub fn place_camp(game: &mut Game, plot: PlotId) -> Result<(), String> {
    insert_camp(game, plot, false)
}

fn insert_camp(game: &mut Game, plot: PlotId, stock: bool) -> Result<(), String> {
    if barbarian(game).is_none()
        || !open_outpost_site(game, plot)
        || game.units.iter().any(|(_, u)| u.plot == plot)
    {
        return Err("invalid barbarian outpost location".into());
    }
    remember_existing_camps(game);
    let kind = if stock {
        let index = u32::try_from(game.systems.npc.camp_history.len())
            .map_err(|_| "Barbarian outpost history is full")?;
        let kind = tribes::classify_stock(game, plot);
        let name = tribes::draw_name(game, kind);
        game.systems.npc.camp_tribe_names.insert(index, name);
        kind
    } else {
        classify_authored(game, plot)
    };
    game.world.camps.insert(
        plot,
        Camp {
            kind,
            next_spawn_turn: game.turn.saturating_add(PEACEFUL_INTERVAL),
            ..Camp::default()
        },
    );
    game.systems.npc.camp_history.push(plot);
    Ok(())
}

fn unit_for(
    rules: &Ruleset,
    game: &Game,
    kind: CampKind,
    role: Role,
    spawn_unit: SpawnUnit,
) -> Option<String> {
    use UnitClass::*;
    let ranged = matches!(
        spawn_unit,
        SpawnUnit::Raid(RaidSlot::Secondary) | SpawnUnit::LegacyRaid(RaidSlot::Secondary)
    );
    let stock_slot = match spawn_unit {
        SpawnUnit::Raid(slot) => Some(slot),
        _ => None,
    };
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
            let matches_class = if let Some(slot) = stock_slot {
                raid_slot(kind, key, d) == Some(slot)
            } else {
                (classes.contains(&d.class) || (mobile_ranged && specialist))
                    && (!mobile_ranged
                        || (d.domain == Domain::Land
                            && d.attack_modes.contains(&AttackMode::Ranged)))
            };
            matches_class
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
                            .any(|p| p.resource.as_deref() == Some(resource.as_str()))
                    })))
        })
        .max_by_key(|(key, d)| (d.era, d.melee.max(d.ranged), std::cmp::Reverse(*key)))
        .map(|(key, _)| key.clone())
        .or_else(|| {
            let key = fallback.filter(|_| stock_slot.is_none())?;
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
    spawn_unit: SpawnUnit,
) -> Option<UnitId> {
    let (key, plot) = if matches!(spawn_unit, SpawnUnit::Initial) {
        let (key, def) = tribes::initial_unit(rules, game, owner, kind, role)?;
        let plot = tribes::initial_unit_site(rules, game, home, owner, role, def)?;
        (key.to_owned(), plot)
    } else {
        let key = unit_for(rules, game, kind, role, spawn_unit)?;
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
        (key, plot)
    };
    let id = crate::engine::create_unit(rules, game, owner, &key, plot);
    if matches!(spawn_unit, SpawnUnit::Initial) {
        // The initial unit has already been processed for this activation.
        game.units.get_mut(id).unwrap().movement = crate::MovementPoints::ZERO;
    } else if role == Role::Guardian && rules.units[&key].can_fortify {
        game.units.get_mut(id).unwrap().fortified = true;
    }
    game.systems.npc.units.insert(id, CampUnit { home, role });
    if matches!(role, Role::Scout { .. }) && tribes::camp_tribe_name(game, home).is_some() {
        game.systems.npc.scout_birth_sight.insert(id, kind);
    }
    Some(id)
}

fn maintain_camp(rules: &Ruleset, game: &mut Game, owner: PlayerId, home: PlotId, kind: CampKind) {
    for role in [Role::Guardian, Role::Scout { report: None }] {
        if !game.systems.npc.units.values().any(|m| {
            m.home == home && std::mem::discriminant(&m.role) == std::mem::discriminant(&role)
        }) {
            spawn(rules, game, home, owner, kind, role, SpawnUnit::Peaceful);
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
    if tribes::camp_tribe_name(game, home).is_some() {
        return;
    }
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
            RaidRoster::for_target(game, target).start(rules, game, home, target);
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
    let archaeology_recorded = game.ruleset_id == crate::content::STOCK_RULESET_ID;
    if archaeology_recorded {
        crate::culture::record_outpost(game, plot, actor, actor_era);
    }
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
            archaeology_recorded,
            plot,
            unit,
        },
    );
    true
}

fn remove_camp_with_clearer(game: &mut Game, plot: PlotId, clearer: Option<PlayerId>) -> bool {
    if !game.world.camps.contains_key(&plot) {
        return false;
    }
    remember_existing_camps(game);
    game.world.camps.remove(&plot);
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
                let (spawn_unit, interval) = if let Some(roster) = &mut camp.raid_roster {
                    let slot = if remaining > roster.secondary_remaining {
                        RaidSlot::Primary
                    } else {
                        roster.secondary_remaining = roster.secondary_remaining.saturating_sub(1);
                        RaidSlot::Secondary
                    };
                    (SpawnUnit::Raid(slot), roster.spawn_interval)
                } else {
                    let (slot, interval) = legacy_raid_spawn(game, camp.kind, remaining);
                    (SpawnUnit::LegacyRaid(slot), interval)
                };
                if game
                    .cities
                    .get(target.city)
                    .is_none_or(|c| c.owner == owner)
                {
                    camp.phase = recover;
                    camp.raid_roster = None;
                } else {
                    let spawned = spawn(
                        rules,
                        game,
                        plot,
                        owner,
                        camp.kind,
                        Role::Raider {
                            target: Some(target),
                        },
                        spawn_unit,
                    )
                    .is_some();
                    if spawned {
                        events.push("A barbarian outpost raised a raider".into());
                    }
                    if spawned || camp.raid_roster.is_some() {
                        camp.phase = if remaining <= 1 {
                            camp.raid_roster = None;
                            camp.next_spawn_turn = game.turn.saturating_add(1);
                            recover
                        } else {
                            camp.next_spawn_turn = game.turn.saturating_add(interval);
                            CampPhase::Raiding {
                                target,
                                remaining: remaining - 1,
                            }
                        };
                    }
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
                        SpawnUnit::Peaceful,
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
    let events = begin_scout_activation(rules, game);
    if scout_reports::scout_birth_sight_pending(game) {
        // Standalone rounds have no managed activation publication.
        crate::visibility::refresh_visibility(rules, game);
    }
    scout_reports::finish_scout_activation(rules, game);
    events
}

/// Camp upkeep runs before the movement planner and scouting behavior nodes.
pub(crate) fn begin_scout_activation(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    super::reconcile(game);
    let Some(owner) = barbarian(game) else {
        return vec![];
    };
    let mut events = vec![];
    let camps: Vec<_> = game.world.camps.keys().copied().collect();
    for plot in camps {
        advance_camp(rules, game, owner, plot, &mut events);
        scout_reports::activate_upkeep(rules, game, plot);
    }
    // Authored outposts retain their scenario scouting behavior.
    let units: Vec<_> = game.systems.npc.units.keys().copied().collect();
    for id in units {
        on_unit_enter(rules, game, id);
    }
    if rules.id == crate::content::STOCK_RULESET_ID {
        tribes::synchronize_research(rules, game, owner);
    }
    if game.systems.npc.spawn_new_camps {
        place_outposts(rules, game, owner, false);
    }
    if game
        .world
        .camps
        .keys()
        .any(|&plot| tribes::camp_tribe_name(game, plot).is_some())
    {
        game.systems.npc.scout_activation_pending = Some(owner);
    }
    events
}

pub(super) fn remember_existing_camps(game: &mut Game) {
    // Old snapshots and scenario builders can supply active camps without a
    // placement history. Their earlier chronology is unavailable.
    let history = &mut game.systems.npc.camp_history;
    let recorded: BTreeSet<_> = history.iter().copied().collect();
    history.extend(
        game.world
            .camps
            .keys()
            .copied()
            .filter(|plot| !recorded.contains(plot)),
    );
}

fn place_outposts(rules: &Ruleset, game: &mut Game, owner: PlayerId, map_setup: bool) {
    remember_existing_camps(game);
    let attempts = camp_placement::attempt_count(game);
    if attempts == 0 {
        return;
    }
    let stock = !map_setup && rules.id == crate::content::STOCK_RULESET_ID;
    let mut candidates = camp_placement::Candidates::find(game);
    for attempt in 0..attempts {
        let rng = if map_setup {
            &mut game.rng.map
        } else {
            &mut game.rng.gameplay
        };
        let Some(plot) = candidates.draw(rng) else {
            break;
        };
        if (attempt == 0 || !camp_placement::too_close_to_camp(game, plot))
            && insert_camp(game, plot, stock).is_ok()
        {
            let kind = game.world.camps[&plot].kind;
            if stock {
                for role in [Role::Guardian, Role::Scout { report: None }] {
                    spawn(rules, game, plot, owner, kind, role, SpawnUnit::Initial);
                }
                scout_reports::activate_upkeep(rules, game, plot);
            } else {
                maintain_camp(rules, game, owner, plot, kind);
            }
        }
    }
}

/// Seed both map features using the map RNG. Later outposts use gameplay RNG.
pub fn seed_map(
    rules: &Ruleset,
    game: &mut Game,
    starts: &[PlotId],
    majors: usize,
    villages: bool,
) {
    if villages {
        seed_villages(game, starts, majors);
    }
    seed_outposts(rules, game);
}

pub(crate) fn seed_villages(game: &mut Game, starts: &[PlotId], majors: usize) {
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

pub(crate) fn seed_outposts(rules: &Ruleset, game: &mut Game) {
    let Some(owner) = barbarian(game) else { return };
    game.systems.npc.spawn_new_camps = true;
    crate::visibility::refresh_visibility(rules, game);
    place_outposts(rules, game, owner, true);
}
