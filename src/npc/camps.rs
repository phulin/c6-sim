use super::*;
use crate::model::ResourceKind;
use crate::{
    environment::HazardMetadata,
    hex::Hex,
    model::{Plot, Terrain, UnitActivity},
    rules::{AttackMode, Domain, Ruleset, UnitAcquisition, UnitClass, UnitDef},
    setup::GameDifficulty,
};

const PEACEFUL_INTERVAL: u32 = 15;
const RECOVERY_TURNS: u32 = 10;
const STOCK_RAID_RECRUITMENT_LIMIT: u32 = 10;
const STOCK_CITY_ATTACK_RECRUITMENT_LIMIT: u32 = 15;
const STOCK_MILITARY_LIMIT: i32 = 5;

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
        let mut roster = Self::unscaled(game, target);
        roster.interval = scaled_interval(game, roster.interval).max(1);
        roster
    }

    fn unscaled(game: &Game, target: RaidTarget) -> Self {
        use GameDifficulty::*;
        let (primary, secondary, interval) = match Self::target_difficulty(game, target) {
            Settler | Chieftain => (1, 0, 2),
            Warlord | Prince | King | Emperor => (2, 1, 2),
            Immortal | Deity => (3, 2, 1),
        };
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
            let Some(def) = rules.units.get(unit.kind) else {
                continue;
            };
            let remaining = match raid_slot(camp.kind, unit.kind, def) {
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
    _rules: &Ruleset,
    game: &mut Game,
    home: PlotId,
    target: RaidTarget,
    city: scout_reports::CityComponent,
) {
    {
        start_stock_operation(game, home, target, city, StockOperationKind::Raid);
    }
}

pub(super) fn start_stock_operation(
    game: &mut Game,
    home: PlotId,
    target: RaidTarget,
    city: scout_reports::CityComponent,
    kind: StockOperationKind,
) {
    stock_reinforcements(game, home);
    let phase = if kind == StockOperationKind::Raid {
        let roster = RaidRoster::unscaled(game, target);
        CampPhase::Raiding {
            target,
            remaining: roster.primary + roster.secondary,
        }
    } else {
        CampPhase::Scouting
    };
    let camp = game.world.camps.get_mut(&home).unwrap();
    camp.phase = phase;
    if kind == StockOperationKind::Raid {
        camp.stock_operations.raid_pillage_score = 0;
    }
    camp.stock_operations.active = Some(StockOperation::start(kind, target, city, game.turn));
}

pub(super) fn scaled_interval(game: &Game, turns: u32) -> u32 {
    turns * crate::environment::speed_percent(game) / 100
}

fn stock_peaceful_interval(kind: CampKind) -> u32 {
    match kind {
        CampKind::Naval => 10,
        CampKind::Land => 15,
        CampKind::Horse => 25,
    }
}

const RECRUIT_TYPES: [OutpostRecruit; 4] = [
    OutpostRecruit::Melee,
    OutpostRecruit::Ranged,
    OutpostRecruit::Siege,
    OutpostRecruit::Support,
];

fn requested_recruits(counts: [u8; 4]) -> VecDeque<OutpostRecruit> {
    RECRUIT_TYPES
        .into_iter()
        .zip(counts)
        .flat_map(|(role, count)| std::iter::repeat_n(role, usize::from(count)))
        .collect()
}

pub(super) fn stock_reinforcements(game: &mut Game, home: PlotId) -> &mut OutpostReinforcements {
    let camp = &game.world.camps[&home];
    if camp.stock_reinforcements.is_none() {
        // Earlier snapshots saved an absolute due turn. Recover the elapsed
        // progress through the previous activation from that schedule.
        let mut reinforcements = OutpostReinforcements {
            military_count: game
                .systems
                .npc
                .units
                .values()
                .filter(|mission| {
                    mission.home == home && mission.role == (Role::Raider { target: None })
                })
                .count() as i32,
            ..OutpostReinforcements::default()
        };
        let last_attempt = match camp.phase {
            CampPhase::Scouting => camp.next_spawn_turn.checked_sub(PEACEFUL_INTERVAL),
            CampPhase::Recovering { until } => until.checked_sub(RECOVERY_TURNS),
            CampPhase::Raiding { remaining, .. } => {
                let interval = if let Some(roster) = camp.raid_roster {
                    let melee = remaining.saturating_sub(roster.secondary_remaining);
                    reinforcements.requested_recruits =
                        requested_recruits([melee, roster.secondary_remaining, 0, 0]);
                    roster.spawn_interval
                } else {
                    for remaining in (1..=remaining).rev() {
                        let (slot, _) = legacy_raid_spawn(game, camp.kind, remaining);
                        reinforcements.requested_recruits.push_back(match slot {
                            RaidSlot::Primary => OutpostRecruit::Melee,
                            RaidSlot::Secondary => OutpostRecruit::Ranged,
                        });
                    }
                    legacy_raid_spawn(game, camp.kind, remaining).1
                };
                reinforcements.raid_started_turn = Some(game.turn);
                camp.next_spawn_turn.checked_sub(interval)
            }
        };
        if let Some(last_attempt) = last_attempt {
            reinforcements.turns_since_attempt =
                game.turn.saturating_sub(1).saturating_sub(last_attempt);
        }
        let camp = game.world.camps.get_mut(&home).unwrap();
        camp.raid_roster = None;
        if matches!(camp.phase, CampPhase::Recovering { .. }) {
            camp.phase = CampPhase::Scouting;
        }
        camp.stock_reinforcements = Some(reinforcements);
    }
    game.world
        .camps
        .get_mut(&home)
        .unwrap()
        .stock_reinforcements
        .as_mut()
        .unwrap()
}

fn raid_slot(kind: CampKind, key: UnitKind, def: &UnitDef) -> Option<RaidSlot> {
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

fn stock_recruit_types(kind: CampKind, recruit: OutpostRecruit) -> &'static [UnitKind] {
    use {CampKind::*, OutpostRecruit::*};
    match (kind, recruit) {
        (Land, Melee) => &[
            UnitKind::Warrior,
            UnitKind::Swordsman,
            UnitKind::Musketman,
            UnitKind::Infantry,
            UnitKind::MechanizedInfantry,
            UnitKind::ManAtArms,
            UnitKind::LineInfantry,
        ],
        (Land, Ranged) => &[
            UnitKind::Slinger,
            UnitKind::Archer,
            UnitKind::Crossbowman,
            UnitKind::FieldCannon,
            UnitKind::Ranger,
            UnitKind::MachineGun,
        ],
        (Horse, Melee) => &[
            BARBARIAN_HORSEMAN,
            UnitKind::Horseman,
            UnitKind::Cavalry,
            UnitKind::Helicopter,
            UnitKind::Courser,
        ],
        (Horse, Ranged) => &[
            BARBARIAN_HORSE_ARCHER,
            UnitKind::Ranger,
            UnitKind::Skirmisher,
        ],
        (Naval, Melee) => &[
            UnitKind::Galley,
            UnitKind::Caravel,
            UnitKind::Ironclad,
            UnitKind::Destroyer,
        ],
        (Naval, Ranged) => &[
            UnitKind::Quadrireme,
            UnitKind::Frigate,
            UnitKind::Privateer,
            UnitKind::Battleship,
            UnitKind::Submarine,
            UnitKind::NuclearSubmarine,
            UnitKind::MissileCruiser,
        ],
        (Land, Siege) => &[
            UnitKind::Catapult,
            UnitKind::Bombard,
            UnitKind::Artillery,
            UnitKind::RocketArtillery,
            UnitKind::Trebuchet,
        ],
        (Horse, Siege) => &[
            UnitKind::HeavyChariot,
            UnitKind::Knight,
            UnitKind::Tank,
            UnitKind::ModernArmor,
            UnitKind::Cuirassier,
        ],
        (Naval, Siege) => stock_recruit_types(kind, Ranged),
        (Land, Support) => &[UnitKind::BatteringRam],
        (Horse | Naval, Support) => &[],
    }
}

fn stock_recruit_slot(kind: CampKind, key: UnitKind) -> Option<usize> {
    // The Naval Siege slot repeats the Naval Ranged tag. The first match wins.
    RECRUIT_TYPES
        .iter()
        .position(|&tag| stock_recruit_types(kind, tag).contains(&key))
}

fn stock_recruit_unit<'a>(
    rules: &'a Ruleset,
    game: &Game,
    owner: PlayerId,
    kind: CampKind,
    recruit: OutpostRecruit,
) -> Option<(UnitKind, &'a UnitDef)> {
    let barbarian = game.players.get(owner)?;
    // The stock type list is in definition order. max_by_key keeps the last tie.
    stock_recruit_types(kind, recruit)
        .iter()
        .rev()
        .filter_map(|&key| rules.units.get(key).map(|def| (key, def)))
        .filter(|(key, def)| {
            (def.acquisition == UnitAcquisition::Trainable
                || matches!(*key, BARBARIAN_HORSEMAN | BARBARIAN_HORSE_ARCHER))
                && def
                    .requirements
                    .technology
                    .as_ref()
                    .is_none_or(|tech| barbarian.technologies.contains(tech))
                && def
                    .requirements
                    .civic
                    .as_ref()
                    .is_none_or(|civic| barbarian.civics.contains(civic))
        })
        .max_by_key(|(_, def)| def.melee)
}

fn spawn_stock_reinforcement(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    home: PlotId,
    kind: CampKind,
    recruit: OutpostRecruit,
) -> Option<UnitId> {
    let (key, def) = stock_recruit_unit(rules, game, owner, kind, recruit)?;
    let geometry = game.board.geometry();
    let center = geometry.hex(home)?;
    let neighbors = [5, 3, 1, 2, 0, 4]
        .into_iter()
        .filter_map(|direction| geometry.id_at(center.neighbor(direction)));
    let candidates = std::iter::once(home).chain(neighbors);
    let plot = tribes::unit_site(rules, game, owner, def, candidates)?;
    let id = crate::engine::create_unit(rules, game, owner, key, plot);
    game.systems.npc.units.insert(
        id,
        CampUnit {
            home,
            role: Role::Raider { target: None },
        },
    );
    Some(id)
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

const SCRIPTED_HORSE_RADIUS: i32 = 6;

fn classify_scripted(game: &Game, plot: PlotId) -> CampKind {
    if game.board.neighbors(plot).iter().any(|p| {
        game.board
            .get(*p)
            .is_some_and(|t| t.terrain == Terrain::Coast && crate::query::is_navigable_water(t))
    }) {
        CampKind::Naval
    } else if nearby_horses(
        game,
        plot,
        SCRIPTED_HORSE_RADIUS,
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
                .is_some_and(|p| p.resource == Some(ResourceKind::Horses) && allowed(p))
        })
    })
}

/// Insert a scripted outpost. Its initial units use the round spawner.
pub fn place_camp(game: &mut Game, plot: PlotId) -> Result<(), String> {
    insert_camp(game, plot, false)
}

fn insert_camp(game: &mut Game, plot: PlotId, automatic: bool) -> Result<(), String> {
    if barbarian(game).is_none()
        || !open_outpost_site(game, plot)
        || game.units.iter().any(|(_, u)| u.plot == plot)
    {
        return Err("invalid barbarian outpost location".into());
    }
    remember_existing_camps(game);
    let kind = if automatic {
        let index = u32::try_from(game.systems.npc.camp_history.len())
            .map_err(|_| "Barbarian outpost history is full")?;
        let kind = tribes::classify_stock(game, plot);
        let name = tribes::draw_name(game, kind);
        game.systems.npc.camp_tribe_names.insert(index, name);
        kind
    } else {
        classify_scripted(game, plot)
    };
    game.world.camps.insert(
        plot,
        Camp {
            kind,
            next_spawn_turn: if automatic {
                0
            } else {
                game.turn.saturating_add(PEACEFUL_INTERVAL)
            },
            stock_reinforcements: automatic.then(OutpostReinforcements::default),
            stock_operations: StockOperations::default(),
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
) -> Option<UnitKind> {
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
    let (classes, baseline, fallback): (&[_], Option<UnitKind>, Option<UnitKind>) =
        match (kind, role, ranged) {
            (_, Role::Guardian, _) => (
                &[AntiCavalry],
                Some(UnitKind::Spearman),
                Some(UnitKind::Warrior),
            ),
            (CampKind::Naval, Role::Scout { .. }, _) => {
                (&[NavalMelee], Some(UnitKind::Galley), None)
            }
            (_, Role::Scout { .. }, _) => (&[Recon], Some(UnitKind::Scout), None),
            (CampKind::Naval, Role::Raider { .. }, true) => {
                (&[NavalRanged], None, Some(UnitKind::Galley))
            }
            (CampKind::Naval, Role::Raider { .. }, false) => {
                (&[NavalMelee, NavalRaider], Some(UnitKind::Galley), None)
            }
            (CampKind::Horse, Role::Raider { .. }, false) => (
                &[LightCavalry, HeavyCavalry],
                Some(mounted_baseline.unwrap_or(UnitKind::HeavyChariot)),
                Some(UnitKind::Warrior),
            ),
            (CampKind::Horse, Role::Raider { .. }, true) if mounted_baseline.is_some() => {
                (&[Recon], Some(BARBARIAN_HORSE_ARCHER), None)
            }
            (_, Role::Raider { .. }, true) => (&[Ranged], Some(UnitKind::Slinger), None),
            (_, Role::Raider { .. }, false) => (&[Melee], Some(UnitKind::Warrior), None),
        };
    let ordinary_unit = |key: UnitKind, def: &UnitDef| {
        def.acquisition == UnitAcquisition::Trainable
            && !rules.unique_content.items.contains_key(key)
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
    let mobile_ranged = baseline == Some(BARBARIAN_HORSE_ARCHER);
    rules
        .units
        .iter()
        .filter(|(key, d)| {
            let specialist = mounted_baseline == Some(*key);
            let matches_class = if let Some(slot) = stock_slot {
                raid_slot(kind, *key, d) == Some(slot)
            } else {
                (classes.contains(&d.class) || (mobile_ranged && specialist))
                    && (!mobile_ranged
                        || (d.domain == Domain::Land
                            && d.attack_modes.contains(&AttackMode::Ranged)))
            };
            matches_class
                && (specialist || ordinary_unit(*key, d))
                && (Some(*key) == baseline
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
                            .any(|p| p.resource == Some(*resource))
                    })))
        })
        .max_by_key(|(key, d)| (d.era, d.melee.max(d.ranged), std::cmp::Reverse(*key)))
        .map(|(key, _)| key.clone())
        .or_else(|| {
            let key = fallback.filter(|_| stock_slot.is_none())?;
            ordinary_unit(key, rules.units.get(key)?).then_some(key)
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
        let domain = rules.units[key].domain;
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
    let id = crate::engine::create_unit(rules, game, owner, key, plot);
    if matches!(spawn_unit, SpawnUnit::Initial) {
        // The initial unit has already been processed for this activation.
        game.units.get_mut(id).unwrap().movement = crate::MovementPoints::ZERO;
    } else if role == Role::Guardian && rules.units[key].can_fortify {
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
    let ignore_woods = crate::tactics::has(game, id, crate::tactics::PromotionId::Sentry);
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

    let unit_plot = Some(game.units.get(unit).unwrap().plot);
    {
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
            archaeology_recorded: true,
            plot,
            unit,
            unit_plot,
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

fn advance_scripted_outpost(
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

fn advance_stock_outpost(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    home: PlotId,
    tribe: CampTribeName,
    events: &mut Vec<String>,
) {
    stock_reinforcements(game, home);
    migrate_stock_raid(game, home);
    let camp = &game.world.camps[&home];
    let rate = camp
        .stock_operations
        .active
        .as_ref()
        .filter(|operation| matches!(operation.stage, StockOperationStage::Recruiting { .. }))
        .map_or_else(
            || stock_peaceful_interval(camp.kind),
            |operation| RaidRoster::unscaled(game, operation.target).interval,
        );
    let interval = scaled_interval(game, rate);
    let reinforcements = stock_reinforcements(game, home);
    reinforcements.turns_since_attempt = reinforcements.turns_since_attempt.saturating_add(1);
    if reinforcements.turns_since_attempt < interval {
        return;
    }
    reinforcements.turns_since_attempt = 0;

    if let Some(recruit) = reinforcements.requested_recruits.pop_front() {
        if spawn_stock_reinforcement(rules, game, owner, home, tribe.kind, recruit).is_some() {
            events.push("A barbarian outpost raised a raider".into());
        }
    } else if reinforcements.military_count < STOCK_MILITARY_LIMIT {
        let ranged_chance =
            if tribe.kind == CampKind::Naval && tribe.variant == CampTribeNameVariant::Two {
                100
            } else {
                25
            };
        let recruit = if game.rng.gameplay.native_below(100) < ranged_chance {
            OutpostRecruit::Ranged
        } else {
            OutpostRecruit::Melee
        };
        if spawn_stock_reinforcement(rules, game, owner, home, tribe.kind, recruit).is_some() {
            stock_reinforcements(game, home).military_count += 1;
            events.push("A barbarian outpost raised a roaming unit".into());
        }
    }
}

fn migrate_stock_raid(game: &mut Game, home: PlotId) {
    let camp = &game.world.camps[&home];
    if camp.stock_operations.active.is_some() {
        return;
    }
    let CampPhase::Raiding { target, .. } = camp.phase else {
        return;
    };
    let converted = scout_reports::CityComponent::for_target(game, target);
    let camp = game.world.camps.get_mut(&home).unwrap();
    let reinforcements = camp.stock_reinforcements.as_mut().unwrap();
    if let Some(city) = converted {
        let since = reinforcements.raid_started_turn.unwrap_or(game.turn);
        camp.stock_operations.active = Some(StockOperation::start(
            StockOperationKind::Raid,
            target,
            city,
            since,
        ));
    } else {
        camp.phase = CampPhase::Scouting;
        reinforcements.raid_started_turn = None;
    }
}

fn city_attack_quota(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    kind: CampKind,
    target: RaidTarget,
) -> [u8; 4] {
    use GameDifficulty::*;
    let mut quota = match RaidRoster::target_difficulty(game, target) {
        Settler | Chieftain => [2, 1, 1, 0],
        Warlord | Prince | King | Emperor => [3, 2, 1, u8::from(kind == CampKind::Land)],
        Immortal | Deity => [4, 3, 2, u8::from(kind == CampKind::Land)],
    };
    if kind == CampKind::Horse && quota[2] == 2 {
        // This difficulty uses the separate, empty Horse Archer category for Siege.
        quota[2] = 0;
    }
    for (count, recruit) in quota.iter_mut().zip(RECRUIT_TYPES) {
        if *count != 0 && stock_recruit_unit(rules, game, owner, kind, recruit).is_none() {
            *count = 0;
        }
    }
    quota
}

pub(super) fn advance_stock_operation(rules: &Ruleset, game: &mut Game, home: PlotId) {
    if game.world.camps[&home].stock_operations.active.is_some() {
        advance_stock_recruitment(rules, game, home);
        operations::advance(rules, game, home);
    }
}

fn advance_stock_recruitment(rules: &Ruleset, game: &mut Game, home: PlotId) {
    use StockOperationKind::*;
    use StockOperationStage::*;
    let camp = &game.world.camps[&home];
    let Some(operation) = camp.stock_operations.active.as_ref() else {
        return;
    };
    let Recruiting { since } = operation.stage else {
        return;
    };
    let target = operation.target;
    let kind = operation.kind;
    let Some(owner) = barbarian(game) else {
        return;
    };
    if game
        .cities
        .get(target.city)
        .is_none_or(|city| city.owner == owner)
    {
        operations::end(game, home);
        return;
    }
    let (quota, limit) = match kind {
        Raid => {
            let roster = RaidRoster::unscaled(game, target);
            (
                [roster.primary, roster.secondary, 0, 0],
                STOCK_RAID_RECRUITMENT_LIMIT,
            )
        }
        CityAttack => (
            city_attack_quota(rules, game, owner, camp.kind, target),
            STOCK_CITY_ATTACK_RECRUITMENT_LIMIT,
        ),
    };
    let mut selected: [Vec<(UnitId, i32)>; 4] = Default::default();
    for id in game.units.ids_for_owner_in_slot_order(owner) {
        let Some(mission) = game.systems.npc.units.get(&id) else {
            continue;
        };
        let unit = game.units.get(id).unwrap();
        if unit.hp <= 0
            || unit.activity != UnitActivity::Idle
            || mission.home != home
            || matches!(mission.role, Role::Raider { target: Some(_) })
            || camp.scouting.has_selected_returning_scout(id)
        {
            continue;
        }
        let Some(category) = stock_recruit_slot(camp.kind, unit.kind) else {
            continue;
        };
        let group = &mut selected[category];
        if group.len() < usize::from(quota[category]) {
            group.push((id, unit.hp));
        } else if let Some(member) = group.iter_mut().find(|(_, hp)| *hp < unit.hp) {
            *member = (id, unit.hp);
        }
    }

    let missing = std::array::from_fn(|slot| quota[slot] - selected[slot].len() as u8);
    let remaining: u8 = missing.iter().sum();
    let timed_out = game.turn.saturating_sub(since) >= scaled_interval(game, limit);
    let camp = game.world.camps.get_mut(&home).unwrap();
    let state = camp.stock_reinforcements.as_mut().unwrap();
    if remaining != 0 {
        state.requested_recruits = requested_recruits(missing);
        if timed_out {
            operations::end(game, home);
        } else if kind == Raid {
            camp.phase = CampPhase::Raiding { target, remaining };
            state.raid_started_turn = Some(since);
        }
        return;
    }

    let operation = camp.stock_operations.active.as_mut().unwrap();
    for (id, _) in selected.into_iter().flatten() {
        let mission = game.systems.npc.units.get_mut(&id).unwrap();
        let original = if matches!(mission.role, Role::Scout { .. }) {
            if matches!(mission.role, Role::Scout { report: Some(_) }) {
                // A Scout can be recruited before its return mission is selected.
                game.bookkeeping.dirty_outposts.insert(home);
            }
            state.recruited_scouts.insert(id);
            Role::Scout { report: None }
        } else {
            mission.role
        };
        operation.members.insert(id, original);
        operation.new_members.push(id);
        mission.role = Role::Raider {
            target: Some(target),
        };
    }
    operation.stage = match kind {
        Raid => Approaching,
        CityAttack => Rallying,
    };
    camp.phase = CampPhase::Scouting;
    state.raid_started_turn = None;
}

/// Advance outpost gameplay independently of NPC action selection.
pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    crate::visibility::invalidate_sight_sources(game);
    let events = begin_scout_activation(rules, game);
    if scout_reports::scout_birth_sight_pending(game) {
        crate::visibility::publish_incremental(rules, game, None, None, &[], None);
    }
    finish_scout_activation(rules, game);
    events
}

pub(crate) fn finish_scout_activation(rules: &Ruleset, game: &mut Game) {
    scout_reports::finish_scout_activation(rules, game);
    if let Some(owner) = barbarian(game) {
        tribes::queue_missing_technology(rules, game, owner);
    }
}

/// Camp upkeep runs before the movement planner and scouting behavior nodes.
/// If provided, the domains come from the managed activation's current rules.
pub(crate) fn begin_scout_activation(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    super::reconcile(game);
    let Some(owner) = barbarian(game) else {
        return vec![];
    };

    {
        tribes::synchronize_research(rules, game, owner);
        if game.systems.npc.spawn_new_camps {
            place_outposts(rules, game, owner, false);
        }
    }
    let mut events = vec![];
    let mut camps: Vec<_> = game.world.camps.keys().copied().collect();
    {
        let npc = &game.systems.npc;
        camps.sort_by_cached_key(|&plot| {
            npc.camp_history_index(plot)
                .filter(|index| npc.camp_tribe_names.contains_key(index))
        });
    }
    for plot in camps {
        if let Some(tribe) = tribes::camp_tribe_name(game, plot) {
            advance_stock_outpost(rules, game, owner, plot, tribe, &mut events);
            scout_reports::activate_upkeep(rules, game, plot);
            advance_stock_operation(rules, game, plot);
        } else {
            advance_scripted_outpost(rules, game, owner, plot, &mut events);
            scout_reports::activate_upkeep(rules, game, plot);
        }
    }
    // Authored outposts retain their scenario scouting behavior.
    let units: Vec<_> = game.systems.npc.units.keys().copied().collect();
    for id in units {
        on_unit_enter(rules, game, id);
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
    let stock = !map_setup;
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
            && insert_camp(game, plot, true).is_ok()
        {
            let kind = game.world.camps[&plot].kind;
            if stock {
                for role in [Role::Guardian, Role::Scout { report: None }] {
                    spawn(rules, game, plot, owner, kind, role, SpawnUnit::Initial);
                }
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
