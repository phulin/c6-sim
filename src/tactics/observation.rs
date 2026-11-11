//! Tactical policy choices use only the observer's serializable knowledge.
use super::*;
use crate::action_space::{ActionFamily, Availability, Family, distance, neighbors};

/// A concealment ability; attack-reveal duration belongs to core unit state.
pub fn concealed(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    game.units.get(id).is_some_and(|u| {
        rules
            .units
            .get(&u.kind)
            .is_some_and(|d| d.class == UnitClass::NavalRaider)
            || u.promotions.contains("camouflage")
            || u.promotions.contains("twilight_veil")
    })
}
/// These units detect stealth inside their own visible sight, beyond adjacency.
pub fn reveals_concealed(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    concealed(rules, game, id)
        || game.units.get(id).is_some_and(|u| {
            matches!(
                rules
                    .unique_content
                    .get(&u.kind)
                    .and_then(|d| d.replaces.as_deref())
                    .unwrap_or(&u.kind),
                "scout" | "destroyer"
            )
        })
}
fn family(commands: Vec<Command>, known: bool, resolves: Vec<crate::engine::Obligation>) -> Family {
    Family {
        availability: if known {
            Availability::Known
        } else {
            Availability::Conditional {
            reason: "Target access, concealed defenders, line of sight or private target abilities may prevent this order".into(),
        }
        },
        resolves,
        choices: ActionFamily::Tactics(commands),
    }
}
fn owned(o: &crate::visibility::Observation, id: UnitId) -> Option<&Unit> {
    o.units
        .iter()
        .find(|(i, _)| *i == id)
        .and_then(|(_, v)| v.owned.as_ref())
}
fn at_war(o: &crate::visibility::Observation, actor: PlayerId) -> bool {
    o.known_players.get(&actor).is_some_and(|p| p.at_war)
}
fn water(t: &Plot) -> bool {
    matches!(t.terrain, Terrain::Coast | Terrain::Ocean)
}
fn target_civilian(rules: &Ruleset, kind: &str) -> bool {
    !matches!(kind, "trader" | "spy")
        && rules
            .units
            .get(kind)
            .is_some_and(|d| d.class == UnitClass::Civilian && (d.can_found || d.can_improve))
}
fn district_targets(
    rules: &Ruleset,
    o: &crate::visibility::Observation,
    state: &Observation,
    id: DistrictId,
) -> Vec<PillageTarget> {
    let Some(view) = state.visible_districts.get(&id) else {
        return Vec::new();
    };
    if view.construction != crate::production::ConstructionStatus::Complete
        || view.pillaged
        || matches!(view.kind.as_str(), "city_center" | "encampment" | "oppidum")
    {
        return Vec::new();
    }
    if let Some((_, d)) = o.owned_districts.iter().find(|(i, _)| *i == id) {
        if d.buildings.is_empty() {
            return vec![PillageTarget::District];
        }
        return d
            .buildings
            .iter()
            .filter(|k| can_pillage_building(rules, d, k))
            .cloned()
            .map(PillageTarget::Building)
            .collect();
    }
    let kind = rules
        .unique_content
        .get(&view.kind)
        .and_then(|d| d.replaces.as_deref())
        .unwrap_or(&view.kind);
    let mut targets = vec![PillageTarget::District];
    targets.extend(
        rules
            .buildings
            .iter()
            .filter(|(_, d)| d.district == kind)
            .map(|(key, _)| PillageTarget::Building(key.clone())),
    );
    targets
}
/// Complete finite tactical candidate families, without consulting a Game or
/// filtering commands through truth-based validation. Conditional choices retain
/// uncertainty rather than exposing hidden target state.
pub fn action_options(rules: &Ruleset, o: &crate::visibility::Observation) -> Vec<Family> {
    let Some(s) = &o.domains.tactics else {
        return Vec::new();
    };
    if !o.player.alive {
        return Vec::new();
    }
    if !s.liberation.is_empty() {
        return s
            .liberation
            .iter()
            .filter(|(id, _)| owned(o, **id).is_some())
            .map(|(&unit, owner)| {
                let mut choices = vec![Command::ResolveCivilian {
                    unit,
                    liberate: false,
                }];
                if s.living_liberation_owners.contains(owner) {
                    choices.push(Command::ResolveCivilian {
                        unit,
                        liberate: true,
                    });
                }
                family(
                    choices,
                    true,
                    vec![crate::engine::Obligation::Civilian(unit)],
                )
            })
            .collect();
    }
    let mut out = Vec::new();
    let mut known = Vec::new();
    let mut uncertain = Vec::new();
    for (id, v) in &o.units {
        let Some(u) = v
            .owned
            .as_ref()
            .filter(|u| u.owner == o.player_id && u.hp > 0)
        else {
            continue;
        };
        let Some(d) = rules.units.get(&u.kind) else {
            continue;
        };
        let linked = s.units.get(id).and_then(|s| s.escort);
        if linked.is_some() {
            known.push(Command::UnlinkEscort { unit: *id });
        }
        if military(rules, u) && linked.is_none() {
            for (civilian_id, civilian_view) in &o.units {
                if civilian_id != id
                    && civilian_view.owned.as_ref().is_some_and(|c| {
                        c.owner == o.player_id && c.plot == u.plot && civilian(rules, c) && c.hp > 0
                    })
                    && !o.domains.trade.as_ref().is_some_and(|t| {
                        t.routes
                            .iter()
                            .any(|r| r.owner == o.player_id && r.trader == *civilian_id)
                    })
                    && s.units.get(civilian_id).is_none_or(|s| s.escort.is_none())
                {
                    known.push(Command::LinkEscort {
                        military: *id,
                        civilian: *civilian_id,
                    });
                }
            }
        }
        if u.movement.is_empty() {
            continue;
        }
        if u.experience
            >= experience_required(
                s.promotion_levels
                    .get(id)
                    .copied()
                    .unwrap_or(u.promotions.len() as u32) as usize,
            )
            || s.free_promotions.get(id).copied().unwrap_or(0) > 0
        {
            known.extend(
                s.promotion_choices
                    .get(id)
                    .into_iter()
                    .flatten()
                    .cloned()
                    .map(|promotion| Command::Promote {
                        unit: *id,
                        promotion,
                    }),
            );
        }
        let adjacent = neighbors(o, u.plot);
        if d.domain != Domain::Air
            && u.kind != "spy"
            && u.attacks_remaining > 0
            && (d.melee > 0 || d.ranged.max(d.bombard) > 0)
            && can_attack_after_moving_observed(rules, o, *id)
        {
            let ranged = d.ranged.max(d.bombard) > 0;
            let range = if ranged {
                o.owned_unit_stats.get(id).map_or(d.range, |s| s.range)
            } else {
                1
            };
            let mut targets: Vec<_> = o
                .units
                .iter()
                .filter(|(target, v)| {
                    at_war(o, v.owner)
                        && support_attack_allowed_observed(rules, o, *id, *target)
                        && rules.units.get(&v.kind).is_some_and(|d| {
                            d.domain != Domain::Air
                                && !matches!(d.class, UnitClass::Civilian | UnitClass::Religious)
                        })
                        && distance(o, u.plot, v.plot).is_some_and(|n| n <= range)
                })
                .map(|(id, _)| crate::engine::AttackTarget::Unit(*id))
                .collect();
            targets.extend(
                o.cities
                    .iter()
                    .filter(|(_, c)| {
                        at_war(o, c.owner)
                            && o.visible.contains(&c.plot)
                            && (!ranged || c.hp > 1)
                            && distance(o, u.plot, c.plot).is_some_and(|n| n <= range)
                    })
                    .map(|(id, _)| crate::engine::AttackTarget::City(*id)),
            );
            if !targets.is_empty() {
                out.push(Family {
                    availability: Availability::Conditional {
                        reason: "Combat line of sight and target access may remain uncertain"
                            .into(),
                    },
                    resolves: Vec::new(),
                    choices: ActionFamily::Attack(crate::action_space::AttackOptions {
                        attacker: *id,
                        targets,
                    }),
                });
            }
        }
        if let Some(tile) = o.known_tiles.get(&u.plot) {
            if d.can_improve && u.charges > 0 && tile.owner == Some(o.player_id) {
                if tile.improvement.as_ref().is_some_and(|i| i.pillaged) {
                    known.push(Command::Repair {
                        unit: *id,
                        target: PillageTarget::Improvement,
                    });
                }
                if tile.road.exists() && tile.pillaged {
                    known.push(Command::Repair {
                        unit: *id,
                        target: PillageTarget::Route,
                    });
                }
            }
            if military(rules, u) && !u.embarked {
                if tile.road.exists() && !tile.pillaged {
                    uncertain.push(Command::Pillage {
                        unit: *id,
                        target: PillageTarget::Route,
                    });
                }
                if tile.owner.is_some_and(|p| at_war(o, p)) {
                    if let Some(i) = tile.improvement.as_ref().filter(|i| !i.pillaged) {
                        let kind = rules
                            .unique_content
                            .get(&i.kind)
                            .and_then(|d| d.replaces.as_deref())
                            .unwrap_or(&i.kind);
                        if plunder(kind, false).is_some() {
                            uncertain.push(Command::Pillage {
                                unit: *id,
                                target: PillageTarget::Improvement,
                            });
                        }
                    }
                    if let Some(district) = tile.district {
                        uncertain.extend(
                            district_targets(rules, o, s, district)
                                .into_iter()
                                .map(|target| Command::Pillage { unit: *id, target }),
                        );
                    }
                }
            }
            if u.kind == "military_engineer" && !u.embarked {
                engineer_options(o, *id, u, tile, &adjacent, &mut uncertain);
            }
        }
        if military(rules, u) && d.domain != Domain::Air && d.class != UnitClass::GiantDeathRobot {
            for (other, view) in &o.units {
                let Some(v) = view.owned.as_ref() else {
                    continue;
                };
                let n = s.units.get(id).map_or(1, |s| s.formation)
                    + s.units.get(other).map_or(1, |s| s.formation);
                if other != id
                    && v.owner == o.player_id
                    && v.hp > 0
                    && v.kind == u.kind
                    && distance(o, u.plot, v.plot).is_some_and(|d| d <= 1)
                    && n <= s.formation_limits.get(id).copied().unwrap_or(1)
                    && n <= s.formation_limits.get(other).copied().unwrap_or(1)
                {
                    known.push(Command::FormFormation {
                        unit: *id,
                        other: *other,
                    });
                }
            }
        }
        if military(rules, u) && !u.embarked && linked.is_none() {
            for (target, enemy) in &o.units {
                if at_war(o, enemy.owner)
                    && target_civilian(rules, &enemy.kind)
                    && distance(o, u.plot, enemy.plot).is_some_and(|d| d <= 1)
                    && !o.units.iter().any(|(other, v)| {
                        *other != *id
                            && v.plot == enemy.plot
                            && (rules.units.get(&v.kind).is_some_and(|d| {
                                d.melee > 0
                                    && !matches!(
                                        d.class,
                                        UnitClass::Civilian
                                            | UnitClass::Support
                                            | UnitClass::Religious
                                    )
                            }) || v.owner == o.player_id
                                && rules
                                    .units
                                    .get(&v.kind)
                                    .is_some_and(|d| d.class == UnitClass::Civilian))
                    })
                    && o.known_tiles.get(&enemy.plot).is_some_and(|t| {
                        t.city.is_none()
                            && t.terrain != Terrain::Mountain
                            && (d.domain == Domain::Sea) == water(t)
                    })
                {
                    uncertain.push(Command::CaptureCivilian {
                        unit: *id,
                        target: *target,
                    });
                }
            }
        }
        if s.coastal_raiders.contains(id) {
            for plot in &adjacent {
                let Some(t) = o
                    .known_tiles
                    .get(plot)
                    .filter(|t| !water(t) && o.visible.contains(plot))
                else {
                    continue;
                };
                let mut targets = Vec::new();
                if o.player.kind != PlayerKind::Barbarian && s.visible_outposts.contains(plot) {
                    targets.push(PillageTarget::Outpost);
                }
                if o.player.kind == PlayerKind::Major
                    && o.domains
                        .npc
                        .as_ref()
                        .is_some_and(|npc| npc.visible_villages.contains(plot))
                {
                    targets.push(PillageTarget::TribalVillage);
                }
                if t.owner.is_some_and(|p| at_war(o, p)) {
                    if t.improvement.as_ref().is_some_and(|i| !i.pillaged) {
                        targets.push(PillageTarget::Improvement);
                    }
                    if let Some(district) = t.district {
                        targets.extend(district_targets(rules, o, s, district));
                    }
                }
                targets.extend(
                    o.units
                        .iter()
                        .filter(|(_, v)| {
                            v.plot == *plot && at_war(o, v.owner) && target_civilian(rules, &v.kind)
                        })
                        .map(|(id, _)| PillageTarget::Civilian(*id)),
                );
                uncertain.extend(targets.into_iter().map(|target| Command::CoastalRaid {
                    unit: *id,
                    plot: *plot,
                    target,
                }));
            }
        }
        if d.class == UnitClass::GiantDeathRobot && o.player.technologies.contains("cybernetics") {
            let exits: BTreeSet<_> = adjacent
                .iter()
                .filter(|p| {
                    o.known_tiles
                        .get(p)
                        .is_some_and(|t| t.terrain == Terrain::Mountain)
                })
                .flat_map(|p| neighbors(o, *p))
                .filter(|p| {
                    distance(o, u.plot, *p) == Some(2)
                        && o.known_tiles
                            .get(p)
                            .is_some_and(|t| t.terrain != Terrain::Mountain)
                })
                .collect();
            uncertain.extend(exits.into_iter().map(|to| Command::Jump { unit: *id, to }));
        }
        if military(rules, u)
            && let Some(trade) = &o.domains.trade
        {
            uncertain.extend(
                trade
                    .routes
                    .iter()
                    .filter(|r| {
                        at_war(o, r.owner)
                            && (r.plot == u.plot
                                || s.coastal_raiders.contains(id) && adjacent.contains(&r.plot))
                    })
                    .map(|r| Command::PlunderTradeRoute {
                        unit: *id,
                        route: r.id,
                    }),
            );
        }
    }
    for (city, v) in &o.cities {
        if v.owner == o.player_id
            && v.walls > 0
            && s.city_attacks_remaining.get(city).copied().unwrap_or(0) > 0
        {
            uncertain.extend(
                o.units
                    .iter()
                    .filter(|(_, u)| {
                        at_war(o, u.owner)
                            && rules.units.get(&u.kind).is_some_and(|d| {
                                d.melee > 0
                                    && !matches!(
                                        d.class,
                                        UnitClass::Civilian
                                            | UnitClass::Religious
                                            | UnitClass::Support
                                    )
                            })
                            && distance(o, v.plot, u.plot).is_some_and(|d| d <= 2)
                    })
                    .map(|(target, _)| Command::CityRangedAttack {
                        city: *city,
                        target: *target,
                    }),
            );
        }
    }
    if !known.is_empty() {
        out.push(family(known, true, Vec::new()));
    }
    if !uncertain.is_empty() {
        out.push(family(uncertain, false, Vec::new()));
    }
    out
}
fn engineer_options(
    o: &crate::visibility::Observation,
    id: UnitId,
    u: &Unit,
    t: &Plot,
    adjacent: &[PlotId],
    out: &mut Vec<Command>,
) {
    let mut work = Vec::new();
    if !water(t) && t.terrain != Terrain::Mountain && t.owner.is_none_or(|p| p == o.player_id) {
        if u.charges > 0 && !t.road.exists() {
            work.push(EngineerWork::Road);
        }
        if t.road != crate::RouteTier::Railroad
            && o.player.technologies.contains("steam_power")
            && o.player.resources.get("iron").copied().unwrap_or(0) > 0
            && o.player.resources.get("coal").copied().unwrap_or(0) > 0
        {
            work.push(EngineerWork::Railroad);
        }
        if u.charges > 0
            && t.owner == Some(o.player_id)
            && t.city.is_none()
            && t.district.is_none()
            && t.improvement.is_none()
        {
            if o.player.technologies.contains("siege_tactics") {
                work.push(EngineerWork::Fort);
            }
            if !t.hills && o.player.technologies.contains("rocketry") {
                work.push(EngineerWork::MissileSilo);
            }
            if !t.hills && t.feature.is_none() && o.player.technologies.contains("flight") {
                work.push(EngineerWork::Airstrip);
            }
        }
    }
    if u.charges > 0 {
        if o.player.technologies.contains("chemistry") {
            work.extend(
                adjacent
                    .iter()
                    .filter(|p| {
                        o.known_tiles.get(p).is_some_and(|t| {
                            t.terrain == Terrain::Mountain
                                && t.owner == Some(o.player_id)
                                && t.improvement.is_none()
                        })
                    })
                    .map(|plot| EngineerWork::MountainTunnel { plot: *plot }),
            );
        }
        work.extend(
            o.cities
                .iter()
                .filter(|(_, v)| {
                    v.owned.as_ref().is_some_and(|c| {
                        c.territory.contains(&u.plot)
                            && c.production.as_ref().is_some_and(|p| match p {
                                Production::District { kind, plot } => {
                                    ["aqueduct", "canal", "dam"].contains(&kind.as_str())
                                        && distance(o, u.plot, *plot).is_some_and(|d| d <= 1)
                                }
                                Production::Building(k) => k == "flood_barrier",
                                _ => false,
                            })
                    })
                })
                .map(|(city, _)| EngineerWork::Contribute { city: *city }),
        );
    }
    out.extend(
        work.into_iter()
            .map(|work| Command::Engineer { unit: id, work }),
    );
}
