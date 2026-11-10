//! One-time grants and authoritative ongoing state, driven by canonical game facts.
use super::*;
use crate::engine::{GameEvent, ProductionSource};
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingUnitGrant {
    pub actor: PlayerId,
    pub city: CityId,
    pub kind: String,
    pub remaining: u32,
}
fn grant_unit(rules: &Ruleset, game: &mut Game, actor: PlayerId, city: CityId, key: &str) -> bool {
    let Some(d) = rules.units.get(key) else {
        return false;
    };
    let Some(c) = game.cities.get(city) else {
        return false;
    };
    if c.owner != actor {
        return false;
    }
    let mut plots: Vec<_> = c
        .territory
        .iter()
        .copied()
        .filter(|p| game.board.distance(c.plot, *p).is_some_and(|d| d <= 3))
        .collect();
    plots.sort_by_key(|p| (game.board.distance(c.plot, *p), *p));
    let civilian = matches!(
        d.class,
        UnitClass::Civilian | UnitClass::Support | UnitClass::Religious
    );
    let plot = plots.into_iter().find(|p| {
        game.board.get(*p).is_some_and(|t| {
            t.owner == Some(actor)
                && t.terrain != Terrain::Mountain
                && match d.domain {
                    Domain::Land => !crate::query::is_water(t),
                    Domain::Sea => crate::query::is_water(t),
                    Domain::Air => t.city.is_some(),
                }
        }) && !game.units.iter().any(|(_, u)| {
            u.plot == *p
                && rules.units.get(&u.kind).is_some_and(|u| {
                    matches!(
                        u.class,
                        UnitClass::Civilian | UnitClass::Support | UnitClass::Religious
                    ) == civilian
                })
        })
    });
    let Some(plot) = plot else { return false };
    crate::engine::create_unit_in_city(rules, game, actor, key, plot, city);
    true
}
fn grant_units(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city: CityId,
    key: &str,
    count: u32,
) {
    let mut remaining = count;
    while remaining > 0 && grant_unit(rules, game, actor, city, key) {
        remaining -= 1
    }
    if remaining > 0 {
        game.systems
            .ordinary_content
            .pending_units
            .push(PendingUnitGrant {
                actor,
                city,
                kind: key.into(),
                remaining,
            })
    }
}
fn retry_units(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let pending = std::mem::take(&mut game.systems.ordinary_content.pending_units);
    for g in pending {
        if g.actor == actor {
            grant_units(rules, game, actor, g.city, &g.kind, g.remaining)
        } else {
            game.systems.ordinary_content.pending_units.push(g)
        }
    }
}
fn boost(rules: &Ruleset, game: &mut Game, actor: PlayerId, key: &str, civic: bool) {
    let p = game.players.get_mut(actor).unwrap();
    let changed = if civic {
        !p.civics.contains(key) && p.boosted_civics.insert(key.into())
    } else {
        !p.technologies.contains(key) && p.boosted_techs.insert(key.into())
    };
    if !changed {
        return;
    }
    crate::environment::research_boosted(game, actor, key, civic);
    let p = game.players.get(actor).unwrap();
    let selected = if civic {
        p.civic.as_deref()
    } else {
        p.researching.as_deref()
    } == Some(key);
    let progress = if civic {
        p.culture_progress
    } else {
        p.science_progress
    };
    if selected
        && crate::query::research_cost_in_game(rules, game, actor, key, civic)
            .is_some_and(|cost| progress >= cost)
    {
        let cost = crate::query::research_cost_in_game(rules, game, actor, key, civic).unwrap();
        let p = game.players.get_mut(actor).unwrap();
        if civic {
            p.culture_progress -= cost
        } else {
            p.science_progress -= cost
        }
        let _ = crate::engine::grant_research(rules, game, actor, key, civic);
    }
}
fn random_research(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    civic: bool,
    count: u32,
    boost_era: Option<Era>,
) {
    for _ in 0..count {
        let p = game.players.get(actor).unwrap();
        let tree = if civic {
            &rules.civics
        } else {
            &rules.technologies
        };
        let researched = if civic { &p.civics } else { &p.technologies };
        let boosted = if civic {
            &p.boosted_civics
        } else {
            &p.boosted_techs
        };
        let choices: Vec<_> = tree
            .iter()
            .filter(|(key, d)| {
                !researched.contains(*key)
                    && if let Some(era) = boost_era {
                        d.era == era && !boosted.contains(*key)
                    } else {
                        d.prerequisites.iter().all(|k| researched.contains(k))
                    }
            })
            .map(|(k, _)| k.clone())
            .collect();
        let Some(n) = game.rng.gameplay.below(choices.len() as u32) else {
            break;
        };
        let key = &choices[n as usize];
        if boost_era.is_some() {
            boost(rules, game, actor, key, civic)
        } else {
            let _ = crate::engine::grant_research(rules, game, actor, key, civic);
        }
    }
}
fn complete_wonder(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city: CityId,
    key: &str,
    trace: &mut Vec<String>,
) {
    if !game
        .systems
        .ordinary_content
        .completed_wonder_grants
        .insert(key.into())
    {
        return;
    }
    let apadana = game.world.wonders.get("apadana") == Some(&city);
    if apadana {
        game.players.get_mut(actor).unwrap().unassigned_envoys += 2;
    }
    let Some(w) = wonder_rule(key) else { return };
    if w.effects
        .iter()
        .any(|e| matches!(e, WonderEffect::BuilderCharges(_)))
    {
        grant_existing_builder_charges(rules, game, actor);
    }
    for grant in w.grants {
        match grant {
            WonderGrant::ReligiousUnit(key, count) => {
                let religion = game
                    .cities
                    .get(city)
                    .and_then(crate::religion::majority)
                    .or_else(|| crate::religion::effective_religion(game, actor));
                if religion.is_some() {
                    grant_units(rules, game, actor, city, key, count)
                }
            }
            WonderGrant::Unit(k, count) => grant_units(rules, game, actor, city, k, count),
            WonderGrant::Envoys(n) => game.players.get_mut(actor).unwrap().unassigned_envoys += n,
            WonderGrant::GovernorTitles(n) => {
                game.players.get_mut(actor).unwrap().governor_titles += n
            }
            WonderGrant::DiplomaticVictory(n) => {
                game.players
                    .get_mut(actor)
                    .unwrap()
                    .diplomatic_victory_points += n
            }
            WonderGrant::GoldPercent(n) => {
                let p = game.players.get_mut(actor).unwrap();
                p.gold = p
                    .gold
                    .saturating_add((i64::from(p.gold) * i64::from(n) / 100) as i32)
            }
            WonderGrant::Population(n) => {
                for (_, c) in game.cities.iter_mut().filter(|(_, c)| c.owner == actor) {
                    c.population = c.population.saturating_add(n)
                }
            }
            WonderGrant::Housing(n) => {
                for (_, c) in game.cities.iter_mut().filter(|(_, c)| c.owner == actor) {
                    c.housing_bonus += n
                }
            }
            WonderGrant::Technology(n) => random_research(rules, game, actor, false, n, None),
            WonderGrant::Civic(n) => random_research(rules, game, actor, true, n, None),
            WonderGrant::CivicBoost(era) => random_research(rules, game, actor, true, 1, Some(era)),
            WonderGrant::TechnologyBoosts(min, max) => {
                let keys: Vec<_> = rules
                    .technologies
                    .iter()
                    .filter(|(_, d)| d.era >= min && d.era <= max)
                    .map(|(k, _)| k.clone())
                    .collect();
                for k in keys {
                    boost(rules, game, actor, &k, false)
                }
            }
            WonderGrant::AllUnitsPromotion => {
                let ids: Vec<_> = game
                    .units
                    .iter()
                    .filter(|(_, u)| {
                        u.owner == actor
                            && rules.units.get(&u.kind).is_some_and(|d| {
                                d.class != UnitClass::Civilian
                                    && d.class != UnitClass::Religious
                                    && d.class != UnitClass::Support
                            })
                    })
                    .map(|(id, _)| id)
                    .collect();
                for id in ids {
                    *game.systems.tactics.free_promotions.entry(id).or_default() += 1;
                }
            }
            WonderGrant::ForeignContinentLowerTierBuildings => {
                let cities: Vec<_> = game
                    .cities
                    .iter()
                    .filter(|(id, c)| {
                        c.owner == actor
                            && city_condition(rules, game, *id, CityCondition::ForeignContinent)
                    })
                    .map(|(id, _)| id)
                    .collect();
                for id in cities {
                    let mut choices: Vec<_> = rules
                        .buildings
                        .iter()
                        .filter(|(_, d)| d.district == "city_center")
                        .filter(|(k, _)| {
                            crate::query::can_produce(
                                rules,
                                game,
                                id,
                                &Production::Building((*k).clone()),
                            )
                            .is_ok()
                        })
                        .map(|(k, d)| (d.cost, k.clone()))
                        .collect();
                    choices.sort();
                    if let Some((_, k)) = choices.first() {
                        let _ = crate::engine::grant_building(rules, game, id, k);
                    }
                }
            }
        }
    }
    trace.push(format!("Wonder {key} completion grants resolved"));
}
pub fn on_event(rules: &Ruleset, game: &mut Game, event: &GameEvent) -> Vec<String> {
    let mut trace = Vec::new();
    match event {
        GameEvent::GreatPersonRecruited {
            actor,
            class: crate::culture::Class::Scientist,
            ..
        } => {
            let owners: Vec<_> = game
                .players
                .ids()
                .filter(|id| {
                    *id != *actor
                        && wonder_effects(game, *id)
                            .any(|(_, e)| e == WonderEffect::ForeignScientistBoost)
                })
                .collect();
            for owner in owners {
                let p = game.players.get(owner).unwrap();
                let choices: Vec<_> = rules
                    .technologies
                    .keys()
                    .filter(|k| !p.technologies.contains(*k) && !p.boosted_techs.contains(*k))
                    .cloned()
                    .collect();
                if let Some(n) = game.rng.gameplay.below(choices.len() as u32) {
                    boost(rules, game, owner, &choices[n as usize], false);
                }
            }
        }

        GameEvent::ProductionCompleted {
            actor,
            city,
            item: Production::Wonder { kind, .. },
            ..
        } => complete_wonder(rules, game, *actor, *city, kind, &mut trace),
        GameEvent::ProductionCompleted {
            actor,
            city,
            item: Production::Building(kind),
            ..
        } => {
            let base = rules
                .unique_content
                .get(kind)
                .and_then(|d| d.replaces.as_deref())
                .unwrap_or(kind);
            if let Some(d) = infrastructure_rule(base) {
                let identity = (*city, kind.clone());
                if d.tier > 0
                    && game
                        .systems
                        .ordinary_content
                        .government_building_titles
                        .insert(identity)
                {
                    game.players.get_mut(*actor).unwrap().governor_titles += 1;
                    let gov = game.players.get(*actor).unwrap().government.clone();
                    game.systems
                        .ordinary_content
                        .legacy_cards
                        .entry(*actor)
                        .or_default()
                        .insert(format!("gov_{gov}"));
                    if d.key == "intelligence_agency" {
                        grant_units(rules, game, *actor, *city, "spy", 1)
                    }
                }
            }
        }
        GameEvent::ProductionCompleted {
            actor,
            city,
            item: Production::Unit(kind),
            source: ProductionSource::Production,
        } => {
            if rules
                .units
                .get(kind)
                .is_some_and(|d| d.domain == Domain::Sea)
                && wonder_effects(game, *actor)
                    .any(|(_, e)| e == WonderEffect::DuplicateTrainedNaval)
            {
                grant_units(rules, game, *actor, *city, kind, 1)
            }
        }
        GameEvent::CityFounded { actor, city } => {
            if infrastructure_effects(rules, game, *actor)
                .any(|(_, e)| e == InfrastructureEffect::NewCityBuilder)
            {
                grant_units(rules, game, *actor, *city, "builder", 1)
            }
        }
        GameEvent::CityCaptured { actor, city, .. } => {
            if game.world.wonders.get("pyramids") == Some(city) {
                grant_existing_builder_charges(rules, game, *actor);
            }

            if infrastructure_effects(rules, game, *actor)
                .any(|(_, e)| matches!(e, InfrastructureEffect::CaptureProduction { .. }))
            {
                game.systems
                    .ordinary_content
                    .capture_production_until
                    .insert(*actor, game.turn + 5);
            }
        }
        GameEvent::UnitKilled {
            actor,
            attacker: Some(unit),
            ..
        } => {
            if infrastructure_effects(rules, game, *actor)
                .any(|(_, e)| matches!(e, InfrastructureEffect::KillHealing(_)))
                && let Some(u) = game.units.get_mut(*unit)
            {
                u.hp = (u.hp + 20).min(100)
            }
        }
        GameEvent::TurnStarted { actor } => {
            retry_units(rules, game, *actor);
            let mut resources = std::collections::BTreeMap::<String, i32>::new();
            for p in &game.board.plots {
                if p.owner == Some(*actor)
                    && !p.pillaged
                    && let Some(k) = &p.resource
                    && rules.resources.get(k).is_some_and(|d| {
                        d.class == ResourceClass::Strategic
                            && d.reveal_technology.as_ref().is_none_or(|t| {
                                game.players.get(*actor).unwrap().technologies.contains(t)
                            })
                            && p.improvement
                                .as_ref()
                                .is_some_and(|i| !i.pillaged && i.kind == d.improvement)
                    })
                {
                    *resources.entry(k.clone()).or_default() +=
                        resource_accumulation_bonus(game, *actor, k);
                }
            }
            for (_, e) in wonder_effects(game, *actor) {
                if let WonderEffect::Resource(k, n) = e {
                    *resources.entry(k.into()).or_default() += n;
                }
            }
            for (id, c) in game.cities.iter().filter(|(_, c)| c.owner == *actor) {
                let n = spaceport_resource_and_power(game, id);
                if n > 0 {
                    *resources.entry("aluminum".into()).or_default() += n as i32;
                }
                let _ = c;
            }
            let cap = resource_stockpile_capacity(rules, game, *actor);
            for (k, n) in resources {
                let stock = game
                    .players
                    .get_mut(*actor)
                    .unwrap()
                    .resources
                    .entry(k)
                    .or_default();
                *stock = stock.saturating_add(n).min(cap);
            }

            let effects: Vec<_> = active_policy_effects(game, *actor).collect();
            let favor = effects
                .iter()
                .map(|e| match e {
                    PolicyEffect::Favor(n) => *n,
                    PolicyEffect::FavorPerBuilding(k, n) => {
                        game.cities
                            .iter()
                            .filter(|(id, c)| {
                                c.owner == *actor && has_building(rules, game, *id, k)
                            })
                            .count() as i32
                            * n
                    }
                    _ => 0,
                })
                .sum::<i32>();
            game.players.get_mut(*actor).unwrap().diplomatic_favor += favor;
        }
        _ => {}
    }
    trace
}
/// Pending automatic rewards are exposed semantically and remain in snapshots when deployment is full.
pub fn pending_unit_grants(game: &Game, actor: PlayerId) -> Vec<PendingUnitGrant> {
    game.systems
        .ordinary_content
        .pending_units
        .iter()
        .filter(|p| p.actor == actor)
        .cloned()
        .collect()
}

/// Called by the origin-aware factory after it has included the continuous Pyramids bonus.
pub fn record_builder_wonder_charge(game: &mut Game, unit: UnitId) {
    if let Some(u) = game.units.get(unit)
        && u.kind == "builder"
        && builder_charges(game, u.owner) > 0
    {
        game.systems
            .ordinary_content
            .pyramids_charged_units
            .insert(unit);
    }
}
fn grant_existing_builder_charges(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let ids: Vec<_> = game
        .units
        .iter()
        .filter(|(_, u)| {
            u.owner == actor && rules.units.get(&u.kind).is_some_and(|d| d.can_improve)
        })
        .map(|(id, _)| id)
        .collect();
    for id in ids {
        if game
            .systems
            .ordinary_content
            .pyramids_charged_units
            .insert(id)
        {
            game.units.get_mut(id).unwrap().charges += 1;
        }
    }
}

pub fn wonder_previously_built(game: &Game, key: &str) -> bool {
    game.world.wonders.contains_key(key)
        || game
            .systems
            .ordinary_content
            .completed_wonder_grants
            .contains(key)
}
