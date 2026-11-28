//! One-time grants and authoritative ongoing state, driven by canonical game facts.
use super::*;
use crate::engine::{GameEvent, ProductionSource};
use crate::model::DistrictKind;
use crate::modifier::UnitAcquisitionSource;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitGrantSource {
    #[default]
    Other,
    AncestralHall,
    StatueOfZeus,
}

impl UnitGrantSource {
    fn is_other(&self) -> bool {
        *self == Self::Other
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingUnitGrant {
    pub actor: PlayerId,
    pub city: CityId,
    pub order: crate::model::UnitOrder,
    pub remaining: u32,
    #[serde(default, skip_serializing_if = "UnitGrantSource::is_other")]
    pub source: UnitGrantSource,
}
fn grant_unit(rules: &Ruleset, game: &mut Game, grant: &PendingUnitGrant) -> bool {
    let actor = grant.actor;
    let city = grant.city;
    let key = &grant.order;
    let Some(d) = rules.units.get(key.as_str()) else {
        return false;
    };
    let Some(c) = game.cities.get(city) else {
        return false;
    };
    if c.owner != actor
        || (key.as_str() == "archaeologist" && !crate::culture::archaeologist_available(game, city))
    {
        return false;
    }
    let plot = if crate::trade::is_trader(key.as_str()) {
        crate::query::construction::truth_unit_deployment(rules, game, city, key.as_str())
            .map(|placement| placement.plot)
    } else {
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
        plots.into_iter().find(|p| {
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
                    && !crate::trade::is_trader(&u.kind)
                    && rules.units.get(u.kind.as_str()).is_some_and(|u| {
                        matches!(
                            u.class,
                            UnitClass::Civilian | UnitClass::Support | UnitClass::Religious
                        ) == civilian
                    })
            })
        })
    };
    let Some(plot) = plot else { return false };
    let source = match grant.source {
        UnitGrantSource::Other | UnitGrantSource::StatueOfZeus => UnitAcquisitionSource::Grant,
        UnitGrantSource::AncestralHall => UnitAcquisitionSource::AncestralHall,
    };
    let id = crate::engine::create_unit_in_city_with_origin(
        rules,
        game,
        actor,
        key.as_str(),
        plot,
        city,
        source,
    );
    crate::formation_production::grant(rules, game, id, key);
    // Kōtoku-in's Warrior Monks use the ordinary grant source, including in older snapshots.
    let kotoku_in = rules.id == crate::content::STOCK_RULESET_ID
        && key.as_str() == "warrior_monk"
        && game
            .systems
            .ordinary_content
            .completed_wonder_grants
            .contains("kotoku_in");
    if grant.source == UnitGrantSource::StatueOfZeus || kotoku_in {
        crate::tactics::on_unit_created(rules, game, id);
    }
    true
}
pub(crate) fn grant_units(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city: CityId,
    key: impl Into<crate::model::UnitOrder>,
    count: u32,
) {
    deploy_grant(
        rules,
        game,
        PendingUnitGrant {
            actor,
            city,
            order: key.into(),
            remaining: count,
            source: UnitGrantSource::Other,
        },
    );
}

fn deploy_grant(rules: &Ruleset, game: &mut Game, mut grant: PendingUnitGrant) {
    while grant.remaining > 0 && grant_unit(rules, game, &grant) {
        grant.remaining -= 1;
    }
    if grant.remaining > 0 {
        game.systems.ordinary_content.pending_units.push(grant);
    }
}
fn retry_units(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let pending = std::mem::take(&mut game.systems.ordinary_content.pending_units);
    for g in pending {
        if g.actor == actor {
            deploy_grant(rules, game, g)
        } else {
            game.systems.ordinary_content.pending_units.push(g)
        }
    }
}
fn boost(rules: &Ruleset, game: &mut Game, actor: PlayerId, key: &str, civic: bool) {
    let _ = crate::research::grant_boost(
        rules,
        game,
        actor,
        key,
        crate::research::ResearchKind::from_civic(civic),
    );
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
        let kind = crate::research::ResearchKind::from_civic(civic);
        let choices: Vec<_> = kind
            .definitions(rules)
            .iter()
            .filter(|(key, d)| {
                if let Some(era) = boost_era {
                    d.era == era && kind.can_receive_boost(p, key)
                } else {
                    !kind.completed(p, key) && d.prerequisites.iter().all(|k| kind.completed(p, k))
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
    let Some(wonder) = rules.wonders.get(key) else {
        return;
    };
    if !game
        .systems
        .ordinary_content
        .completed_wonder_grants
        .insert(key.into())
    {
        return;
    }
    let envoys: u32 = wonder_effects(rules, game, actor)
        .filter_map(|(_, source, effect)| match effect {
            WonderEffect::EnvoysPerWonder(amount) if source == city => Some(*amount),
            _ => None,
        })
        .sum();
    game.players.get_mut(actor).unwrap().unassigned_envoys += envoys;
    if wonder_builder_charges(wonder).is_some() {
        grant_existing_builder_charges(rules, game, actor, city);
    }
    for grant in &wonder.grants {
        match *grant {
            WonderGrant::QueuedReligiousUnit(..) => {}
            WonderGrant::ReligiousUnit(ref key, count) => {
                let religion = game
                    .cities
                    .get(city)
                    .and_then(crate::religion::majority)
                    .or_else(|| crate::religion::effective_religion(game, actor));
                if religion.is_some() {
                    grant_units(rules, game, actor, city, key, count)
                }
            }
            WonderGrant::Unit(ref kind, count) if key == "statue_of_zeus" => deploy_grant(
                rules,
                game,
                PendingUnitGrant {
                    actor,
                    city,
                    order: kind.as_str().into(),
                    remaining: count,
                    source: UnitGrantSource::StatueOfZeus,
                },
            ),
            WonderGrant::Unit(ref k, count) => grant_units(rules, game, actor, city, k, count),
            WonderGrant::Envoys(n) => game.players.get_mut(actor).unwrap().unassigned_envoys += n,
            WonderGrant::GovernorTitles(n) => game
                .players
                .get_mut(actor)
                .unwrap()
                .grant_governor_titles(rules, n),
            WonderGrant::DiplomaticVictory(n) => {
                game.players
                    .get_mut(actor)
                    .unwrap()
                    .diplomatic_victory_points += n
            }
            WonderGrant::GoldPercent(n) => {
                let p = game.players.get_mut(actor).unwrap();
                if !p.in_anarchy() {
                    p.gold.credit_balance_percent(n);
                }
            }
            WonderGrant::Population(n) => {
                for id in game.players.get(actor).unwrap().cities.clone() {
                    let c = game.cities.get_mut(id).unwrap();
                    let previous = c.population;
                    c.population = previous.saturating_add(n);
                    if crate::city_economy::uses_stored_workforce(rules) {
                        crate::city_economy::population_changed(rules, game, id, previous);
                    }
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
            WonderGrant::AllUnitsPromotion
                if rules.id == crate::content::STOCK_RULESET_ID && key == "terracotta_army" =>
            {
                let ids: Vec<_> = game.units.ids_for_owner_in_slot_order(actor).collect();
                for id in ids {
                    let Some(unit) = game.units.get(id).filter(|unit| unit.hp > 0) else {
                        continue;
                    };
                    if unit.kind == "spy" && rules.units.get_kind(&unit.kind).is_some() {
                        crate::espionage::award_promotion_experience(rules, game, actor, id);
                    } else {
                        crate::tactics::award_experience_to_next_promotion(rules, game, id);
                    }
                }
            }
            WonderGrant::AllUnitsPromotion => {
                let ids: Vec<_> = game
                    .units
                    .iter()
                    .filter(|(_, u)| {
                        u.owner == actor
                            && rules.units.get(u.kind.as_str()).is_some_and(|d| {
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
                            && city_condition(
                                rules,
                                game,
                                *id,
                                &CityCondition::<Key>::ForeignContinent,
                            )
                    })
                    .map(|(id, _)| id)
                    .collect();
                for id in cities {
                    let mut choices: Vec<_> = rules
                        .buildings
                        .iter()
                        .filter(|(_, d)| d.district == DistrictKind::CityCenter)
                        .filter(|(k, _)| {
                            crate::query::can_produce(
                                rules,
                                game,
                                id,
                                &Production::Building(game.building_kind_for_key(k)),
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
                        && wonder_effects(rules, game, *id)
                            .any(|(_, _, e)| *e == WonderEffect::ForeignScientistBoost)
                })
                .collect();
            for owner in owners {
                let p = game.players.get(owner).unwrap();
                let choices: Vec<_> = rules
                    .technologies
                    .keys()
                    .filter(|k| crate::research::ResearchKind::Technology.can_receive_boost(p, k))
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
            plaza_legacy_resolved,
            ..
        } => {
            if let Some(d) = installed_infrastructure_rule(rules, kind)
                && d.tier > 0
            {
                plaza_title(
                    rules,
                    game,
                    *actor,
                    d.tier,
                    PlazaTitleSource::Building(d.key.into()),
                );
                if !crate::government::uses_stock_access(rules) {
                    award_authored_legacy(rules, game, *actor, d.tier);
                    crate::government::grant_policy_configuration(rules, game, *actor);
                } else if !plaza_legacy_resolved
                    && game.cities.get(*city).is_some_and(|state| {
                        state.owner == *actor
                            && state.districts.iter().any(|id| {
                                game.districts
                                    .get(*id)
                                    .is_some_and(|district| district.buildings.is_installed(kind))
                            })
                    })
                {
                    // Older saves can contain completion events queued before installation
                    // settled stock legacy cards.
                    award_stock_legacy(rules, game, *actor, d.tier);
                }
                // Separate physical-completion callback, even after lifetime rewards.
                if d.key == "intelligence_agency" {
                    grant_units(rules, game, *actor, *city, "spy", 1)
                }
            }
        }
        GameEvent::ProductionCompleted {
            actor,
            item: Production::District { kind, .. },
            ..
        } if government_plaza_district(rules, *kind) => {
            plaza_title(rules, game, *actor, 0, PlazaTitleSource::District);
        }
        GameEvent::ProductionCompleted {
            actor,
            city,
            item: Production::District { kind, plot, .. },
            source: ProductionSource::Production | ProductionSource::Purchase,
            ..
        } if diplomatic_quarter_district(rules, *kind) => {
            diplomatic_quarter_envoy(game, *actor, *city, *plot, *kind);
        }

        GameEvent::ProductionCompleted {
            actor,
            city,
            item: Production::Unit(kind),
            source: ProductionSource::Production,
            ..
        } => {
            if rules
                .units
                .get(kind.as_str())
                .is_some_and(|d| d.domain == Domain::Sea)
                && wonder_effects(rules, game, *actor)
                    .any(|(_, _, e)| *e == WonderEffect::DuplicateTrainedNaval)
            {
                grant_units(rules, game, *actor, *city, kind, 1)
            }
        }
        GameEvent::CityFounded { actor, city } => {
            if infrastructure_effects(rules, game, *actor)
                .any(|(_, e)| e == InfrastructureEffect::NewCityBuilder)
            {
                deploy_grant(
                    rules,
                    game,
                    PendingUnitGrant {
                        actor: *actor,
                        city: *city,
                        order: "builder".into(),
                        remaining: 1,
                        source: UnitGrantSource::AncestralHall,
                    },
                );
            }
        }
        GameEvent::CityCaptured { actor, city, .. } => {
            grant_existing_builder_charges(rules, game, *actor, *city);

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
        GameEvent::TurnStarted { actor } => retry_units(rules, game, *actor),
        _ => {}
    }
    trace
}
pub(crate) fn government_and_policy_favor(rules: &Ruleset, game: &Game, actor: PlayerId) -> i64 {
    let favor = active_policy_effects(rules, game, actor)
        .map(|e| match e {
            PolicyEffect::Favor(n) => i64::from(*n),
            PolicyEffect::FavorPerBuilding(k, n) => {
                game.cities
                    .iter()
                    .filter(|(id, c)| c.owner == actor && has_building(rules, game, *id, k))
                    .count() as i64
                    * i64::from(*n)
            }
            _ => 0,
        })
        .sum::<i64>();
    let government = crate::government::abilities(rules, game, actor).map_or(0, |a| {
        i64::from(a.favor_per_turn)
            + if a.renaissance_walls_favor == 0 {
                0
            } else {
                i64::from(a.renaissance_walls_favor)
                    * game
                        .cities
                        .iter()
                        .filter(|(id, c)| {
                            c.owner == actor && has_building(rules, game, *id, "renaissance_walls")
                        })
                        .count() as i64
            }
    });
    favor + government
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

/// Record newly credited sources and return the charges to add in the unit factory.
pub fn record_builder_wonder_charge(rules: &Ruleset, game: &mut Game, unit: UnitId) -> u32 {
    let Some(recipient) = game.units.get(unit) else {
        return 0;
    };
    let mut total = 0u32;
    let ledger = &mut game.systems.ordinary_content.builder_charged_units;
    for (key, city) in game.world.operational_wonders() {
        if wonder_charge_recipient(rules, key, recipient)
            && game
                .cities
                .get(*city)
                .is_some_and(|c| c.owner == recipient.owner)
            && let Some(amount) = rules
                .wonders
                .get(key.as_str())
                .and_then(wonder_builder_charges)
            && ledger
                .entry(key.as_str().to_owned())
                .or_default()
                .insert(unit)
        {
            total = total.saturating_add(amount);
        }
    }
    total
}

fn wonder_charge_recipient(rules: &Ruleset, wonder: &str, unit: &crate::model::Unit) -> bool {
    if rules.id == crate::content::STOCK_RULESET_ID && wonder == "pyramids" {
        return unit.kind == "builder";
    }
    rules
        .units
        .get(unit.kind.as_str())
        .is_some_and(|definition| definition.can_improve)
}

pub(crate) fn grant_existing_builder_charges(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city: CityId,
) {
    if game.cities.get(city).is_none_or(|host| host.owner != actor) {
        return;
    }
    for (key, &source) in game.world.operational_wonders() {
        if source != city {
            continue;
        }
        let Some(amount) = rules
            .wonders
            .get(key.as_str())
            .and_then(wonder_builder_charges)
        else {
            continue;
        };
        if amount == 0 {
            continue;
        }
        let charged = game
            .systems
            .ordinary_content
            .builder_charged_units
            .entry(key.as_str().to_owned())
            .or_default();
        for (id, unit) in game
            .units
            .iter_mut()
            .filter(|(_, unit)| unit.owner == actor && wonder_charge_recipient(rules, key, unit))
        {
            if charged.insert(id) {
                unit.charges = unit.charges.saturating_add(amount);
            }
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

fn diplomatic_quarter_envoy(
    game: &mut Game,
    actor: PlayerId,
    city: CityId,
    plot: PlotId,
    kind: DistrictKind,
) {
    let Some(host) = game.cities.get(city).filter(|host| host.owner == actor) else {
        return;
    };
    if game.board.geometry().distance(host.plot, plot) != Some(1) {
        return;
    }
    let Some(id) = game.board.get(plot).and_then(|tile| tile.district) else {
        return;
    };
    if game.districts.get(id).is_some_and(|district| {
        district.city == city
            && district.kind == kind
            && crate::production::district_completed(district)
    }) && let Some(player) = game.players.get_mut(actor)
        && game
            .systems
            .ordinary_content
            .diplomatic_quarter_envoys
            .insert(id)
    {
        player.unassigned_envoys = player.unassigned_envoys.saturating_add(1);
    }
}

fn plaza_title(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    tier: u8,
    source: PlazaTitleSource,
) {
    let Some(player) = game.players.get_mut(actor) else {
        return;
    };
    let state = &mut game.systems.ordinary_content;
    let new_title = if crate::government::uses_stock_access(rules) {
        // Older snapshots recorded one title per tier without identifying the
        // source building. Retain that claim because the Plaza can be rebuilt.
        !state.government_plaza_titles.contains(&(actor, tier))
            && state.government_plaza_title_sources.insert((actor, source))
    } else {
        state.government_plaza_titles.insert((actor, tier))
    };
    if new_title {
        player.grant_governor_titles(rules, 1);
    }
}

/// Settle stock card availability while the building and its original owner
/// are both present, even when the other completion effects are still queued.
pub(crate) fn plaza_building_installed(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    building: &str,
) -> bool {
    if !crate::government::uses_stock_access(rules) {
        return false;
    }
    let Some(definition) =
        installed_infrastructure_rule(rules, building).filter(|definition| definition.tier > 0)
    else {
        return false;
    };
    award_stock_legacy(rules, game, actor, definition.tier);
    true
}

fn award_stock_legacy(rules: &Ruleset, game: &mut Game, actor: PlayerId, tier: u8) {
    let player = game.players.get(actor).unwrap();
    let identity = player
        .last_adopted_government_by_tier
        .get(&tier)
        .unwrap_or(&player.government);
    if let Some((key, _)) = rules.policies.iter().find(|(_, policy)| {
        policy.eligibility.legacy_government.as_deref() == Some(identity.as_str())
    }) && game
        .systems
        .ordinary_content
        .legacy_cards
        .entry(actor)
        .or_default()
        .insert(key.clone())
    {
        crate::government::grant_policy_configuration(rules, game, actor);
    }
}

pub(crate) fn plaza_buildings_destroyed(rules: &Ruleset, game: &mut Game, district: &District) {
    if !crate::government::uses_stock_access(rules)
        || !government_plaza_district(rules, district.kind)
    {
        return;
    }
    let Some(city) = game.cities.get(district.city) else {
        return;
    };
    let actor = city.owner;
    let ownership = &mut game.systems.ordinary_content.legacy_cards;
    let Some(owned) = ownership.get_mut(&actor) else {
        return;
    };
    let tiers: BTreeSet<_> = district
        .buildings
        .installed()
        .filter_map(|key| installed_infrastructure_rule(rules, key))
        .map(|definition| definition.tier)
        .filter(|tier| *tier > 0)
        .collect();
    if tiers.is_empty() {
        return;
    }
    let retired: BTreeSet<_> = owned
        .extract_if(.., |key| {
            legacy_policy_tier(rules, key).is_some_and(|tier| tiers.contains(&tier))
        })
        .collect();
    if owned.is_empty() {
        ownership.remove(&actor);
    }
    if !retired.is_empty() {
        let player = game.players.get_mut(actor).unwrap();
        if player.policies.retire(&rules.policies, &retired) {
            player.last_policy_change_turn = None;
        }
    }
}

fn legacy_policy_tier(rules: &Ruleset, key: &str) -> Option<u8> {
    let government = rules
        .policies
        .get(key)?
        .eligibility
        .legacy_government
        .as_ref()?;
    Some(government_tier(rules, government))
}

fn award_authored_legacy(rules: &Ruleset, game: &mut Game, actor: PlayerId, tier: u8) {
    let Some(player) = game.players.get(actor) else {
        return;
    };
    if !(1..=3).contains(&tier) || government_tier(rules, &player.government) < tier {
        return;
    }
    let Some(identity) = player.last_adopted_government_by_tier.get(&tier) else {
        return;
    };
    let state = &mut game.systems.ordinary_content;
    let earned = state.legacy_cards.entry(actor).or_default();
    if earned
        .iter()
        .any(|key| legacy_policy_tier(rules, key) == Some(tier))
    {
        return;
    }
    earned.extend(
        rules
            .policies
            .iter()
            .filter(|(_, p)| p.eligibility.legacy_government.as_deref() == Some(identity.as_str()))
            .map(|(k, _)| k.clone()),
    );
}
