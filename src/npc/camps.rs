use super::*;
use crate::{
    model::{Game, PlayerKind, Terrain},
    rules::{Domain, Ruleset, UnitClass},
};

fn barbarian(game: &Game) -> Option<PlayerId> {
    game.players
        .iter()
        .find(|(_, p)| p.alive && p.kind == PlayerKind::Barbarian)
        .map(|(id, _)| id)
}
fn land(game: &Game, plot: PlotId) -> bool {
    game.board.get(plot).is_some_and(|p| {
        !matches!(
            p.terrain,
            Terrain::Coast | Terrain::Ocean | Terrain::Mountain
        )
    })
}
fn classify(game: &Game, plot: PlotId) -> CampKind {
    if game.board.neighbors(plot).iter().any(|p| {
        game.board
            .get(*p)
            .is_some_and(|t| t.terrain == Terrain::Coast)
    }) {
        CampKind::Naval
    } else if game.board.plots.iter().enumerate().any(|(i, p)| {
        p.resource.as_deref() == Some("horses")
            && game
                .board
                .distance(plot, PlotId(i as u32))
                .is_some_and(|d| d <= 6)
    }) {
        CampKind::Horse
    } else {
        CampKind::Land
    }
}
/// Explicit fixture/setup construction; live respawn adds fog/distance constraints.
pub fn place_camp(game: &mut Game, plot: PlotId) -> Result<(), String> {
    if barbarian(game).is_none()
        || !land(game, plot)
        || game.board.get(plot).is_none_or(|p| {
            p.owner.is_some() || p.resource.is_some() || p.city.is_some() || p.improvement.is_some()
        })
        || game.world.camps.contains_key(&plot)
        || game.systems.npc.villages.contains(&plot)
    {
        return Err("invalid barbarian outpost location".into());
    }
    let camp = Camp {
        kind: classify(game, plot),
        next_spawn_turn: game.turn,
        ..Camp::default()
    };
    game.world.camps.insert(plot, camp);
    Ok(())
}
fn unlocked(rules: &Ruleset, game: &Game, key: &str) -> bool {
    let d = &rules.units[key];
    if rules.unique_content.contains_key(key) || d.domain == Domain::Air {
        return false;
    }
    let majors: Vec<_> = game
        .players
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        .map(|(_, p)| p)
        .collect();
    d.requirements.technology.as_ref().is_none_or(|technology| {
        !majors.is_empty()
            && majors
                .iter()
                .filter(|p| p.technologies.contains(technology))
                .count()
                * 2
                >= majors.len()
    }) && d.requirements.civic.as_ref().is_none_or(|civic| {
        !majors.is_empty()
            && majors.iter().filter(|p| p.civics.contains(civic)).count() * 2 >= majors.len()
    }) && d.requirements.resource.as_ref().is_none_or(|resource| {
        game.board
            .plots
            .iter()
            .any(|p| p.resource.as_ref() == Some(resource))
    })
}
fn unit_for(
    rules: &Ruleset,
    game: &Game,
    kind: CampKind,
    role: Role,
    ranged: bool,
) -> Option<String> {
    let classes: &[UnitClass] = match (kind, role, ranged) {
        (_, Role::Guardian, _) => &[UnitClass::AntiCavalry, UnitClass::Melee],
        (CampKind::Naval, Role::Scout, _) => &[UnitClass::NavalMelee],
        (_, Role::Scout, _) => &[UnitClass::Recon],
        (CampKind::Naval, Role::Raider, true) => &[UnitClass::NavalRanged],
        (CampKind::Naval, Role::Raider, false) => &[UnitClass::NavalMelee, UnitClass::NavalRaider],
        (CampKind::Horse, Role::Raider, false) => {
            &[UnitClass::LightCavalry, UnitClass::HeavyCavalry]
        }
        (_, Role::Raider, true) => &[UnitClass::Ranged],
        (_, Role::Raider, false) => &[UnitClass::Melee, UnitClass::AntiCavalry],
    };
    rules
        .units
        .iter()
        .filter(|(key, d)| classes.contains(&d.class) && unlocked(rules, game, key))
        .max_by_key(|(key, d)| (d.era, d.melee.max(d.ranged), std::cmp::Reverse(*key)))
        .map(|(key, _)| key.clone())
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
    let d = &rules.units[&key];
    let plot = std::iter::once(home)
        .chain(game.board.neighbors(home))
        .find(|p| {
            let domain_ok = match d.domain {
                Domain::Land => land(game, *p),
                Domain::Sea => game
                    .board
                    .get(*p)
                    .is_some_and(|t| matches!(t.terrain, Terrain::Coast | Terrain::Ocean)),
                Domain::Air => false,
            };
            domain_ok
                && game
                    .board
                    .get(*p)
                    .is_some_and(|t| t.owner.is_none() && t.city.is_none())
                && !game.units.iter().any(|(_, u)| u.plot == *p)
                && (role != Role::Guardian || *p == home)
        })?;
    let id = crate::engine::create_unit(rules, game, owner, &key, plot);
    if role == Role::Guardian {
        game.units.get_mut(id).unwrap().fortified = true;
    }
    game.systems.npc.units.insert(
        id,
        CampUnit {
            home,
            role,
            report: None,
            orphaned: false,
        },
    );
    Some(id)
}
/// Called after a successful move and visibility refresh; scouting is gameplay,
/// whereas choosing a route home is an observation-driven NPC policy decision.
pub fn on_unit_moved(rules: &Ruleset, game: &mut Game, id: UnitId) {
    let Some(mission) = game.systems.npc.units.get(&id).cloned() else {
        return;
    };
    if mission.orphaned
        || mission.role != Role::Scout
        || !game.world.camps.contains_key(&mission.home)
    {
        return;
    }
    let Some(unit) = game.units.get(id) else {
        return;
    };
    if game
        .players
        .get(unit.owner)
        .is_none_or(|p| p.kind != PlayerKind::Barbarian)
    {
        return;
    }
    let position = unit.plot;
    let sight = crate::query::unit_stats(rules, game, id).map_or(2, |s| s.sight);
    let target = mission.report.or_else(|| {
        game.cities
            .iter()
            .filter(|(_, c)| {
                c.owner != unit.owner
                    && game
                        .board
                        .distance(position, c.plot)
                        .is_some_and(|d| d <= sight)
                    && crate::geography::line_of_sight_with_woods(game, position, c.plot, false)
            })
            .min_by_key(|(city, c)| (game.board.distance(position, c.plot), *city))
            .map(|(_, c)| c.plot)
    });
    let Some(target) = target else { return };
    game.systems.npc.units.get_mut(&id).unwrap().report = Some(target);
    // Scouts can report from adjacent land; naval scouts cannot enter the camp.
    if game
        .board
        .distance(position, mission.home)
        .is_some_and(|d| d <= 1)
        && matches!(game.world.camps[&mission.home].phase, CampPhase::Scouting)
    {
        let remaining = 3 + game.rng.gameplay.below(4).unwrap() as u8;
        let camp = game.world.camps.get_mut(&mission.home).unwrap();
        camp.phase = CampPhase::Raiding { target, remaining };
        camp.next_spawn_turn = game.turn;
        game.systems.npc.units.get_mut(&id).unwrap().report = None;
    }
}
/// Canonical OutpostCleared event listener; never grants a second camp reward.
pub fn outpost_cleared(game: &mut Game, plot: PlotId) {
    for mission in game
        .systems
        .npc
        .units
        .values_mut()
        .filter(|m| m.home == plot)
    {
        mission.orphaned = true;
        mission.report = None;
    }
}
/// Approximate standard-mode schedules, independent of NPC action selection.
pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let Some(owner) = barbarian(game) else {
        return vec![];
    };
    let mut events = vec![];
    game.systems
        .npc
        .units
        .retain(|id, _| game.units.contains(*id));
    let missing: Vec<_> = game
        .systems
        .npc
        .units
        .values()
        .filter(|m| !m.orphaned && !game.world.camps.contains_key(&m.home))
        .map(|m| m.home)
        .collect();
    for plot in missing {
        outpost_cleared(game, plot);
    }
    let scouts: Vec<_> = game.systems.npc.units.keys().copied().collect();
    for id in scouts {
        on_unit_moved(rules, game, id);
    }
    let camps: Vec<_> = game.world.camps.keys().copied().collect();
    for plot in camps {
        if game
            .board
            .get(plot)
            .is_none_or(|p| p.owner.is_some() || p.city.is_some())
        {
            game.world.camps.remove(&plot);
            outpost_cleared(game, plot);
            continue;
        }
        let mut camp = game.world.camps[&plot].clone();
        if !camp.initialized {
            camp.kind = classify(game, plot);
        }
        for role in [Role::Guardian, Role::Scout] {
            if !game
                .systems
                .npc
                .units
                .values()
                .any(|m| m.home == plot && m.role == role && !m.orphaned)
            {
                spawn(rules, game, plot, owner, camp.kind, role, false);
            }
        }
        camp.initialized = true;
        if let CampPhase::Recovering { until } = camp.phase
            && game.turn >= until
        {
            camp.phase = CampPhase::Scouting;
        }
        if game.turn >= camp.next_spawn_turn {
            match camp.phase.clone() {
                CampPhase::Raiding { target, remaining } => {
                    if !game
                        .cities
                        .iter()
                        .any(|(_, c)| c.plot == target && c.owner != owner)
                    {
                        camp.phase = CampPhase::Recovering {
                            until: game.turn.saturating_add(10),
                        };
                    } else if spawn(
                        rules,
                        game,
                        plot,
                        owner,
                        camp.kind,
                        Role::Raider,
                        remaining % 2 == 0,
                    )
                    .is_some()
                    {
                        camp.phase = if remaining <= 1 {
                            CampPhase::Recovering {
                                until: game.turn.saturating_add(10),
                            }
                        } else {
                            CampPhase::Raiding {
                                target,
                                remaining: remaining - 1,
                            }
                        };
                        camp.next_spawn_turn = game.turn.saturating_add(1);
                        events.push("A reported barbarian outpost raised a raider".into());
                    }
                }
                CampPhase::Scouting if camp.initialized => {
                    // Low-rate roaming defenders remain distinct from reported raids.
                    if spawn(rules, game, plot, owner, camp.kind, Role::Raider, false).is_some() {
                        events.push("A barbarian outpost raised a roaming unit".into());
                    }
                    camp.next_spawn_turn = game.turn.saturating_add(15);
                }
                _ => {}
            }
        }
        game.world.camps.insert(plot, camp);
    }
    if game.systems.npc.spawn_new_camps {
        respawn(game);
    }
    events
}
fn respawn(game: &mut Game) {
    let limit = game
        .players
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        .count()
        * 3;
    if game.world.camps.len() >= limit {
        return;
    }
    let candidates: Vec<_> = (0..game.board.plots.len())
        .map(|i| PlotId(i as u32))
        .filter(|plot| {
            land(game, *plot)
                && game.board.get(*plot).is_some_and(|p| {
                    p.owner.is_none()
                        && p.city.is_none()
                        && p.resource.is_none()
                        && p.improvement.is_none()
                })
                && !game.systems.npc.villages.contains(plot)
                && !game.units.iter().any(|(_, u)| u.plot == *plot)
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
    place_camp(game, candidates[index]).expect("preflighted camp respawn");
}
