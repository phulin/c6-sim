//! Tactical policy choices use only the observer's serializable knowledge.
use super::*;
use crate::action_space::{ActionFamily, Availability, Family, distance, neighbors};

#[path = "attack_discovery.rs"]
mod attack_discovery;
#[path = "local_units.rs"]
mod local_units;

/// A concealment ability; attack-reveal duration belongs to core unit state.
pub fn concealed(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    game.units.get(id).is_some_and(|u| {
        rules
            .units
            .get(u.kind.as_str())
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
                    .get(u.kind.as_str())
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
        .and_then(|(_, v)| v.owned.as_deref())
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
    units: &local_units::LocalUnits<'_>,
    plot: PlotId,
    tile: &Plot,
) -> Vec<PillageTarget> {
    let Some(district) = tile
        .district
        .and_then(|id| state.visible_districts.get(&id))
    else {
        return Vec::new();
    };
    let Some(buildings) = state.local_pillage_buildings.get(&plot) else {
        return Vec::new();
    };
    // Co-located and adjacent military units are visible, including concealed
    // units in the ordinary adjacency detection radius.
    if district.plot != plot
        || !o.visible.contains(&plot)
        || units.at(plot).iter().any(|(_, unit)| {
            unit.plot == plot && at_war(o, unit.owner) && military_kind(rules, &unit.kind)
        })
    {
        return Vec::new();
    }
    std::iter::once(PillageTarget::District)
        .chain(buildings.iter().cloned().map(PillageTarget::Building))
        .filter(|target| {
            pillage::district_target_allowed(
                rules,
                &district.kind,
                district.construction,
                district.pillaged,
                buildings.iter().map(String::as_str),
                target,
            )
        })
        .collect()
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
    let mut uncertain = paradrop::action_options(rules, o);
    let mut attack_targets = attack_discovery::Targets::new(o, s);
    let units = local_units::LocalUnits::new(&o.units);
    let mut nearby_ranks = Vec::new();
    let speed_percent = o.game_speed_percent.unwrap_or(100);
    for (id, v) in &o.units {
        let Some(u) = v
            .owned
            .as_deref()
            .filter(|u| u.owner == o.player_id && u.hp > 0)
        else {
            continue;
        };
        let Some(d) = rules.units.get(u.kind.as_str()) else {
            continue;
        };
        let linked = s.units.get(id).is_some_and(|state| state.escort.is_some());
        if linked {
            known.push(Command::UnlinkEscort { unit: *id });
        }
        let is_military = military(rules, u);
        for (target, view) in units.at(u.plot).iter() {
            let Some(target_unit) = view.owned.as_deref().filter(|unit| unit.plot == u.plot) else {
                continue;
            };
            let Some(link) = escorts::Link::prepare(rules, &s.units, *id, *target, |peer| {
                let unit = if peer == *id {
                    Some(u)
                } else if peer == *target {
                    Some(target_unit)
                } else {
                    owned(o, peer)
                };
                unit.filter(|unit| {
                    unit.owner == o.player_id
                        && unit.hp > 0
                        && !o.domains.trade.as_ref().is_some_and(|trade| {
                            trade
                                .routes
                                .iter()
                                .any(|r| r.owner == o.player_id && r.trader == peer)
                        })
                })
            }) else {
                continue;
            };
            known.push(if link.matches_legacy(*id, *target) {
                Command::LinkEscort {
                    military: *id,
                    civilian: *target,
                }
            } else {
                Command::LinkEscortFrom {
                    unit: *id,
                    target: *target,
                }
            });
        }
        if let Some(assessment) = combat_assessment::Assessment::observed(rules, o, *id, u) {
            for mode in &d.attack_modes {
                let Ok(mode_assessment) = assessment.mode(*mode) else {
                    continue;
                };
                let mut targets = Vec::new();
                let mut unconfirmed = Vec::new();
                attack_targets.visit(u.plot, &mode_assessment, |target, sight| match sight {
                    Ok(crate::geography::Sight::Clear) => targets.push(target),
                    Ok(crate::geography::Sight::Unconfirmed) => unconfirmed.push(target),
                    _ => {}
                });
                if !unconfirmed.is_empty() {
                    out.push(Family {
                        availability: Availability::Unconfirmed {
                            reason: "Ranged line of sight needs current tile knowledge".into(),
                        },
                        resolves: Vec::new(),
                        choices: ActionFamily::Attack(crate::action_space::AttackOptions {
                            mode: *mode,
                            attacker: *id,
                            targets: unconfirmed,
                        }),
                    });
                }
                if !targets.is_empty() {
                    out.push(Family {
                        availability: Availability::Conditional {
                            reason: "Target access or private abilities may prevent this order"
                                .into(),
                        },
                        resolves: Vec::new(),
                        choices: ActionFamily::Attack(crate::action_space::AttackOptions {
                            mode: *mode,
                            attacker: *id,
                            targets,
                        }),
                    });
                }
            }
        }
        // Wolfpack can retain an attack after exhausting movement.
        if u.movement.is_empty() {
            continue;
        }
        if u.promotion_ready
            || u.experience
                >= experience_required_at_speed(
                    s.promotion_levels
                        .get(id)
                        .copied()
                        .unwrap_or(u.promotions.len() as u32) as usize,
                    speed_percent,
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
        if let Some(tile) = o.known_tiles.get(&u.plot) {
            if crate::engine::workers::capabilities(rules, u).repair
                && u.charges > 0
                && (tile.owner == Some(o.player_id)
                    || pillage::neutral_engineer_infrastructure(tile))
            {
                if crate::engine::workers::improvement_repair_available(
                    tile,
                    crate::environment::known_drought_at(o, u.plot),
                ) {
                    known.push(Command::Repair {
                        unit: *id,
                        target: PillageTarget::Improvement,
                    });
                }
                if tile.owner == Some(o.player_id) && tile.route_is_pillaged() {
                    known.push(Command::Repair {
                        unit: *id,
                        target: PillageTarget::Route,
                    });
                }
            }
            if pillage::direct_pillager(rules, u) {
                if tile.operational_route().exists() {
                    uncertain.push(Command::Pillage {
                        unit: *id,
                        target: PillageTarget::Route,
                    });
                }
                let hostile = pillage::hostile_tile(tile, |owner| at_war(o, owner));
                if (hostile || pillage::neutral_engineer_infrastructure(tile))
                    && pillage::improvement_target_allowed(rules, tile)
                {
                    uncertain.push(Command::Pillage {
                        unit: *id,
                        target: PillageTarget::Improvement,
                    });
                }
                if hostile {
                    known.extend(
                        district_targets(rules, o, s, &units, u.plot, tile)
                            .into_iter()
                            .map(|target| Command::Pillage { unit: *id, target }),
                    );
                }
            }
            if u.kind == "military_engineer" && !u.embarked {
                engineer_options(rules, o, *id, u, tile, &adjacent, &mut uncertain);
            }
        }
        let nearby = is_military.then(|| units.nearby(u.plot, &adjacent, &mut nearby_ranks));
        if d.domain != Domain::Air
            && d.class != UnitClass::GiantDeathRobot
            && let Some(nearby) = &nearby
        {
            for (other, view) in nearby.iter() {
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
        if !linked && let Some(nearby) = &nearby {
            for (target, enemy) in nearby.iter() {
                if at_war(o, enemy.owner)
                    && (!crate::bridges::observed_deck(rules, o, enemy.plot)
                        || crate::bridges::deck_unit(rules, &u.kind, u.embarked)
                            == crate::bridges::deck_unit(rules, &enemy.kind, enemy.embarked))
                    && target_civilian(rules, &enemy.kind)
                    && distance(o, u.plot, enemy.plot).is_some_and(|d| d <= 1)
                    && !crate::cliffs::observed_blocked(rules, o, *id, u, enemy.plot)
                    && !units.at(enemy.plot).iter().any(|(other, v)| {
                        *other != *id
                            && v.plot == enemy.plot
                            && (!crate::bridges::observed_deck(rules, o, enemy.plot)
                                || crate::bridges::deck_unit(rules, &v.kind, v.embarked)
                                    == crate::bridges::deck_unit(
                                        rules,
                                        &enemy.kind,
                                        enemy.embarked,
                                    ))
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
                            && if d.domain == Domain::Sea {
                                (water(t)
                                    || crate::canals::observed_naval_passage(rules, o, enemy.plot))
                                    && crate::canals::observed_naval_edge(o, u.plot, enemy.plot)
                            } else {
                                d.domain == Domain::Land
                                    && (!crate::bridges::observed_deck(rules, o, u.plot)
                                        || u.plot == enemy.plot
                                        || crate::bridges::observed_land_edge(
                                            rules, o, u.plot, enemy.plot,
                                        ))
                                    && (!water(t)
                                        || crate::bridges::observed_land_edge(
                                            rules, o, u.plot, enemy.plot,
                                        )
                                        || u.plot == enemy.plot
                                            && crate::bridges::observed_deck(rules, o, enemy.plot))
                            }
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
                    .filter(|t| coastal::land_target(t) && o.visible.contains(plot))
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
                if pillage::hostile_tile(t, |owner| at_war(o, owner)) {
                    if pillage::improvement_target_allowed(rules, t) {
                        targets.push(PillageTarget::Improvement);
                    }
                    known.extend(
                        district_targets(rules, o, s, &units, *plot, t)
                            .into_iter()
                            .map(|target| Command::CoastalRaid {
                                unit: *id,
                                plot: *plot,
                                target,
                            }),
                    );
                }
                targets.extend(
                    units
                        .at(*plot)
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
        if let Some(trade) = &o.domains.trade
            && !trade.routes.is_empty()
            && crate::trade::can_plunder_with(rules, o.player_id, u)
        {
            uncertain.extend(
                trade
                    .routes
                    .iter()
                    .filter(|r| {
                        let coastal = s.coastal_raiders.contains(id) && adjacent.contains(&r.plot);
                        if !at_war(o, r.owner)
                            || !o.visible.contains(&r.plot)
                            || (u.plot != r.plot && !coastal)
                        {
                            return false;
                        }
                        units.at(r.plot).iter().any(|(trader_id, trader)| {
                            *trader_id == r.trader
                                && trader.plot == r.plot
                                && crate::trade::plunder_reaches(
                                    rules,
                                    u,
                                    r.plot,
                                    crate::trade::RouteDomain::from_sea(trader.embarked),
                                    crate::bridges::observed_deck(rules, o, r.plot),
                                    coastal,
                                )
                        })
                    })
                    .map(|r| Command::PlunderTradeRoute {
                        unit: *id,
                        route: r.id,
                    }),
            );
        }
    }
    for (district, site) in &s.fortified_sites {
        if site.owner == o.player_id
            && site.completed
            && site.inner_hp > 0
            && site.remaining > 0
            && site.owned.as_ref().is_some_and(|s| s.shots_used == 0)
            && !o
                .units
                .iter()
                .any(|(_, u)| u.plot == site.plot && at_war(o, u.owner))
        {
            for (target, u) in &o.units {
                if at_war(o, u.owner)
                    && !crate::fortifications::observed_protects(o, u.owner, u.plot)
                    && rules.units.get(&u.kind).is_some_and(|d| {
                        d.melee > 0
                            && !matches!(
                                d.class,
                                UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
                            )
                    })
                    && (rules.units[&u.kind].domain != Domain::Air
                        || (u.patrolling && !crate::air::protected_patrol_observed(o, u.plot)))
                    && distance(o, site.plot, u.plot).is_some_and(|n| n <= 2)
                {
                    let command = Command::DistrictRangedAttack {
                        district: *district,
                        target: *target,
                    };
                    match crate::geography::observed_line_of_sight(o, site.plot, u.plot) {
                        crate::geography::Sight::Clear => uncertain.push(command),
                        crate::geography::Sight::Blocked => {}
                        crate::geography::Sight::Unconfirmed => out.push(Family {
                            availability: Availability::Unconfirmed {
                                reason: "Ranged line of sight needs current tile knowledge".into(),
                            },
                            resolves: Vec::new(),
                            choices: ActionFamily::Tactics(vec![command]),
                        }),
                    }
                }
            }
        }
    }
    for (city, v) in &o.cities {
        if v.owner == o.player_id
            && v.hp > 0
            && !o
                .units
                .iter()
                .any(|(_, u)| u.plot == v.plot && at_war(o, u.owner))
            && v.walls > 0
            && s.city_attacks_remaining.get(city).copied().unwrap_or(0) > 0
        {
            let candidates = o
                .units
                .iter()
                .filter(|(_, u)| {
                    at_war(o, u.owner)
                        && !crate::fortifications::observed_protects(o, u.owner, u.plot)
                        && (rules.units[&u.kind].domain != Domain::Air
                            || (u.patrolling && !crate::air::protected_patrol_observed(o, u.plot)))
                        && rules.units.get(&u.kind).is_some_and(|d| {
                            d.melee > 0
                                && !matches!(
                                    d.class,
                                    UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
                                )
                        })
                        && distance(o, v.plot, u.plot).is_some_and(|d| d <= 2)
                })
                .collect::<Vec<_>>();
            let mut unconfirmed = Vec::new();
            for (target, u) in candidates {
                let command = Command::CityRangedAttack {
                    city: *city,
                    target: *target,
                };
                match crate::geography::observed_line_of_sight(o, v.plot, u.plot) {
                    crate::geography::Sight::Clear => uncertain.push(command),
                    crate::geography::Sight::Blocked => {}
                    crate::geography::Sight::Unconfirmed => unconfirmed.push(command),
                }
            }
            if !unconfirmed.is_empty() {
                out.push(Family {
                    availability: Availability::Unconfirmed {
                        reason: "Ranged line of sight needs current tile knowledge".into(),
                    },
                    resolves: Vec::new(),
                    choices: ActionFamily::Tactics(unconfirmed),
                });
            }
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
    rules: &Ruleset,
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
        if u.charges > 0 && t.city.is_none() && t.district.is_none() && t.improvement.is_none() {
            if t.feature.is_none() && o.player.technologies.contains("siege_tactics") {
                work.push(EngineerWork::Fort);
            }
            if t.owner == Some(o.player_id)
                && !t.hills
                && o.player.technologies.contains("rocketry")
            {
                work.push(EngineerWork::MissileSilo);
            }
        }
    }
    if u.charges > 0 {
        if u.hp > 0
            && o.player.technologies.contains("flight")
            && engineers::airstrip_site(t, o.player_id)
            && o.worker.as_ref().is_some_and(|facts| {
                facts.ready_units.contains(&id) && facts.unrestricted_sites.contains(&u.plot)
            })
        {
            work.push(EngineerWork::Airstrip);
        }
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
        work.extend(o.cities.iter().filter_map(|(id, view)| {
            let city = view.owned.as_ref().filter(|c| c.owner == o.player_id)?;
            let production = city.production.as_ref()?;
            (city.territory.contains(&u.plot)
                && engineers::contribution_site(rules, production, |plot| {
                    distance(o, u.plot, plot)
                })
                && !contribution_already_funded(o, *id, city, production))
            .then_some(EngineerWork::Contribute { city: *id })
        }));
    }
    out.extend(
        work.into_iter()
            .map(|work| Command::Engineer { unit: id, work }),
    );
}

fn contribution_already_funded(
    o: &crate::visibility::Observation,
    city_id: CityId,
    city: &City,
    production: &Production,
) -> bool {
    let Production::District { kind, plot, .. } = production else {
        return false;
    };
    // A visible placement and the owner's record can establish the locked cost.
    // Other prices can depend on facts outside this observation.
    if !o.visible.contains(plot) {
        return false;
    }
    let Some(id) = o.known_tiles.get(plot).and_then(|tile| tile.district) else {
        return false;
    };
    let Some((_, district)) = o.owned_districts.iter().find(|(observed, district)| {
        *observed == id
            && district.city == city_id
            && district.kind == *kind
            && district.plot == *plot
            && !crate::production::district_completed(district)
    }) else {
        return false;
    };
    let cost = if district.construction_cost_is_fixed {
        district.construction_cost
    } else {
        crate::query::scale_production_cost(
            district.construction_cost,
            o.game_speed_percent.unwrap_or(100),
        )
    };
    cost <= city.production_bank.invested(production)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        content::stock_ruleset,
        setup::{GameConfig, new_game},
        visibility::{self, UnitView},
    };

    const ACTOR: PlayerId = PlayerId(0);
    const RIVAL: PlayerId = PlayerId(1);

    fn fixture() -> (Ruleset, visibility::Observation) {
        let rules = stock_ruleset();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
        game.players.get_mut(ACTOR).unwrap().met.insert(RIVAL);
        let mut o = visibility::observe_with_rules(&rules, &game, ACTOR).unwrap();
        o.width = 8;
        o.height = 3;
        o.wrap_x = true;
        o.known_tiles = (0..24)
            .map(|p| {
                (
                    PlotId(p),
                    Plot {
                        terrain: Terrain::Grassland,
                        ..Plot::default()
                    },
                )
            })
            .collect();
        o.visible = o.known_tiles.keys().copied().collect();
        o.known_cliff_edges.clear();
        o.domains = visibility::DomainViews {
            tactics: Some(Observation::default()),
            ..Default::default()
        };
        o.units = (100..132)
            .map(|id| entry(PlayerId(2), id, "builder", 23))
            .collect();
        (rules, o)
    }

    fn entry(owner: PlayerId, id: u32, kind: &str, plot: u32) -> (UnitId, UnitView) {
        (
            UnitId(id),
            UnitView::from_unit(
                &Unit {
                    owner,
                    kind: kind.into(),
                    plot: PlotId(plot),
                    hp: 100,
                    ..Unit::default()
                },
                ACTOR,
            ),
        )
    }

    fn commands(rules: &Ruleset, o: &visibility::Observation) -> Vec<Command> {
        action_options(rules, o)
            .into_iter()
            .filter_map(|family| match family.choices {
                ActionFamily::Tactics(commands) => Some(commands),
                _ => None,
            })
            .flatten()
            .collect()
    }

    #[test]
    fn indexed_tactical_choices_preserve_imported_unit_positions_and_order() {
        let (rules, mut o) = fixture();
        let mut actor = entry(ACTOR, 9, "warrior", 0);
        actor.1.owned.as_mut().unwrap().movement = crate::MovementPoints::ONE;
        let mut builder = entry(ACTOR, 7, "builder", 0);
        builder.1.plot = PlotId(18);
        // Both projections of this Warrior are nearby, across different edges.
        let mut across_wrap = entry(ACTOR, 6, "warrior", 7);
        across_wrap.1.plot = PlotId(1);
        let other = entry(ACTOR, 2, "warrior", 0);
        let right = entry(RIVAL, 8, "settler", 8);
        let left = entry(RIVAL, 1, "settler", 7);
        o.units.extend([
            actor,
            builder.clone(),
            across_wrap.clone(),
            right,
            other,
            builder,
            left.clone(),
            across_wrap,
            left,
        ]);
        o.domains.tactics.as_mut().unwrap().formation_limits =
            [(UnitId(9), 2), (UnitId(6), 2), (UnitId(2), 2)].into();
        let o: visibility::Observation =
            serde_json::from_slice(&serde_json::to_vec(&o).unwrap()).unwrap();
        let actual: Vec<_> = commands(&rules, &o)
            .into_iter()
            .filter_map(|command| match command {
                Command::LinkEscort {
                    military: UnitId(9),
                    civilian,
                } => Some(civilian),
                Command::FormFormation {
                    unit: UnitId(9),
                    other,
                } => Some(other),
                Command::CaptureCivilian {
                    unit: UnitId(9),
                    target,
                } => Some(target),
                _ => None,
            })
            .collect();
        assert_eq!(actual, [7, 7, 6, 2, 6, 8, 1, 1].map(UnitId));
    }

    #[test]
    fn indexed_civilian_capture_checks_occupants_on_the_matching_bridge_band() {
        let (rules, mut o) = fixture();
        let plot = PlotId(9);
        let kind = String::from("golden_gate_bridge");
        let tile = o.known_tiles.get_mut(&plot).unwrap();
        tile.terrain = Terrain::Coast;
        tile.wonder = Some(kind.clone());
        o.construction = Some(crate::query::construction::ConstructionFacts {
            wonder_sites: [(
                plot,
                WonderSite {
                    city: CityId(0),
                    kind,
                    layout: WonderLayout::Bridge { axis: 0 },
                    status: crate::production::ConstructionStatus::Complete,
                    admitted_feature: None,
                },
            )]
            .into(),
            ..Default::default()
        });
        let capture = Command::CaptureCivilian {
            unit: UnitId(9),
            target: UnitId(1),
        };
        for (attacker, embarked, other_band) in
            [("warrior", false, "galley"), ("galley", true, "warrior")]
        {
            let mut actor = entry(ACTOR, 9, attacker, plot.0);
            actor.1.owned.as_mut().unwrap().movement = crate::MovementPoints::ONE;
            let mut target = entry(RIVAL, 1, "builder", plot.0);
            target.1.embarked = embarked;
            o.units
                .extend([actor, target, entry(RIVAL, 3, other_band, plot.0)]);
            assert!(commands(&rules, &o).contains(&capture));
            o.units.last_mut().unwrap().1.kind = attacker.into();
            assert!(!commands(&rules, &o).contains(&capture));
            o.units.truncate(32);
        }
    }
}
