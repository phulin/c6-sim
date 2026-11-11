//! Mission effects enter the same gameplay stores and transitions as ordinary actions.
use super::*;
use crate::{culture::WorkKind, research::ResearchKind};

pub(super) struct Operation {
    pub city: CityId,
    pub owner: PlayerId,
    pub mission: Mission,
    pub district: Option<DistrictId>,
}

impl Operation {
    pub(super) fn effect(&self, rules: &Ruleset, game: &mut Game, id: UnitId) -> bool {
        let spy = &game.systems.espionage.spies[&id];
        let rank = spy.level;
        let actor = spy.owner;
        if self.district.is_some_and(|district| {
            game.districts
                .get(district)
                .is_none_or(|d| d.city != self.city || !crate::production::district_operational(d))
        }) {
            return false;
        }
        match self.mission {
            Mission::SiphonFunds => siphon_funds(rules, game, id, actor, self),
            Mission::StealTechBoost => grant_stolen_eureka(rules, game, actor, self.owner),
            Mission::GreatWorkHeist => self
                .district
                .is_some_and(|d| steal_work(game, actor, self.city, d)),
            Mission::DisruptRocketry => self.district.is_some_and(|id| pillage_district(game, id)),
            Mission::SabotageProduction => {
                self.district.is_some_and(|id| pillage_buildings(game, id))
            }
            Mission::BreachDam => self.district.is_some_and(|d| breach_dam(game, d)),
            Mission::RecruitPartisans => self
                .district
                .is_some_and(|d| recruit_partisans(rules, game, d)),
            Mission::FomentUnrest => game.cities.get_mut(self.city).is_some_and(|city| {
                let before = city.loyalty;
                city.loyalty = city.loyalty.saturating_sub(20 + 5 * i32::from(rank)).max(0);
                city.loyalty != before
            }),
            Mission::NeutralizeGovernor => {
                let turns = duration(
                    7 + u32::from(rank),
                    crate::environment::speed_percent(game),
                    100,
                );
                crate::diplomacy::neutralize_governor(game, self.city, turns)
            }
            Mission::FabricateScandal => scandal(game, actor, self.owner, rank),
            Mission::GainSources | Mission::ListeningPost | Mission::Counterspy => false,
        }
    }
}

fn siphon_funds(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    actor: PlayerId,
    operation: &Operation,
) -> bool {
    // Approximate attributable income with the city's modeled gross gold. Duration is
    // locked at start, so policy swaps during the operation cannot change the estimate.
    let turns = game.systems.espionage.siphon_turns.remove(&id).unwrap_or(8);
    let income = crate::query::city_yields(rules, game, operation.city)
        .gold
        .max(0);
    let treasury = game.players.get(operation.owner).unwrap().gold.max(0);
    let headroom = i32::MAX.saturating_sub(game.players.get(actor).unwrap().gold);
    let gold = (i64::from(income) * i64::from(turns)).min(i64::from(treasury.min(headroom))) as i32;
    if gold == 0 {
        return false;
    }
    game.players.get_mut(operation.owner).unwrap().gold -= gold;
    game.players.get_mut(actor).unwrap().gold += gold;
    true
}

pub(super) fn grant_stolen_eureka(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    owner: PlayerId,
) -> bool {
    let attacker = game.players.get(actor).unwrap();
    let defender = game.players.get(owner).unwrap();
    let choices: Vec<_> = defender
        .technologies
        .iter()
        .filter(|key| {
            rules.technologies.contains_key(*key)
                && !attacker.technologies.contains(*key)
                && !attacker.boosted_techs.contains(*key)
        })
        .cloned()
        .collect();
    let Some(index) = game.rng.gameplay.below(choices.len() as u32) else {
        return false;
    };
    crate::research::grant_boost(
        rules,
        game,
        actor,
        &choices[index as usize],
        ResearchKind::Technology,
    )
    .expect("validated stolen eureka target")
}

fn steal_work(game: &mut Game, actor: PlayerId, city: CityId, district: DistrictId) -> bool {
    let buildings = &game.districts.get(district).unwrap().buildings;
    let mut works: Vec<_> = game
        .systems
        .culture
        .works
        .iter()
        .enumerate()
        .filter(|(id, work)| {
            work.location.city == city
                && buildings.contains(&work.location.building)
                && !game.systems.culture.destroyed_works.contains(&(*id as u32))
        })
        .collect();
    works.sort_by_key(|(id, work)| {
        (
            match work.kind {
                WorkKind::Writing => 0,
                WorkKind::Art(_) | WorkKind::Artifact => 1,
                WorkKind::Music => 2,
                _ => 3,
            },
            *id,
        )
    });
    let destination = works.into_iter().find_map(|(id, work)| {
        game.cities
            .iter()
            .filter(|(_, c)| c.owner == actor)
            .flat_map(|(home, _)| crate::culture::slots(game, home))
            .find(|slot| {
                crate::culture::can_place_work(game, actor, slot, work.kind)
                    && !game
                        .systems
                        .culture
                        .works
                        .iter()
                        .enumerate()
                        .any(|(i, work)| {
                            work.location == *slot
                                && !game.systems.culture.destroyed_works.contains(&(i as u32))
                        })
            })
            .map(|slot| (id, slot))
    });
    let Some((id, slot)) = destination else {
        return false;
    };
    game.systems.culture.works[id].location = slot;
    game.systems
        .culture
        .work_created_turn
        .insert(id as u32, game.turn);
    true
}

fn pillage_district(game: &mut Game, id: DistrictId) -> bool {
    let Some(district) = game.districts.get_mut(id) else {
        return false;
    };
    district.pillaged = true;
    true
}

fn pillage_buildings(game: &mut Game, id: DistrictId) -> bool {
    let Some(district) = game.districts.get_mut(id) else {
        return false;
    };
    let pillaged = std::mem::take(&mut district.buildings);
    if pillaged.is_empty() {
        return false;
    }
    game.systems
        .tactics
        .pillaged_buildings
        .entry(id)
        .or_default()
        .extend(pillaged);
    true
}

fn breach_dam(game: &mut Game, district: DistrictId) -> bool {
    let plot = game.districts.get(district).unwrap().plot;
    let populations: Vec<_> =
        crate::environment::disaster_footprint(game, crate::environment::DisasterKind::Flood, plot)
            .iter()
            .filter_map(|p| game.board.get(*p)?.city)
            .filter_map(|id| Some((id, game.cities.get(id)?.population)))
            .collect();
    pillage_district(game, district);
    crate::environment::resolve_disaster(game, crate::environment::DisasterKind::Flood, plot, 2);
    for (city, old) in populations {
        if game.cities.get(city).is_some_and(|c| c.population != old) {
            crate::religion::on_population_changed(game, city, old);
        }
    }
    true
}

fn recruit_partisans(rules: &Ruleset, game: &mut Game, district: DistrictId) -> bool {
    let Some(barbarian) = game
        .players
        .iter()
        .find(|(_, p)| p.alive && p.kind == PlayerKind::Barbarian)
        .map(|(id, _)| id)
    else {
        return false;
    };
    let Some((kind, _)) = rules
        .units
        .iter()
        .filter(|(key, def)| {
            def.domain == Domain::Land
                && def.class == UnitClass::AntiCavalry
                && def.era <= game.world.era
                && !rules.unique_content.contains_key(*key)
        })
        .max_by_key(|(_, d)| (d.era, d.melee))
    else {
        return false;
    };
    let plot = game.districts.get(district).unwrap().plot;
    let slots: Vec<_> = game
        .board
        .neighbors(plot)
        .into_iter()
        .filter(|&plot| {
            game.board.get(plot).is_some_and(|p| {
                !crate::query::is_water(p) && p.terrain != Terrain::Mountain && p.city.is_none()
            }) && !game
                .units
                .iter()
                .any(|(_, unit)| unit.kind != "spy" && unit.plot == plot)
        })
        .collect();
    if slots.is_empty() {
        return false;
    }
    let count = 2 + game.rng.gameplay.below(3).unwrap() as usize;
    for plot in slots.into_iter().take(count) {
        crate::engine::create_unit(rules, game, barbarian, kind, plot);
    }
    pillage_district(game, district)
}

fn scandal(game: &mut Game, actor: PlayerId, city_state: PlayerId, rank: u8) -> bool {
    if crate::diplomacy::suzerain(game, city_state) == Some(actor) {
        return false;
    }
    let rival = game
        .players
        .iter()
        .filter(|(id, p)| {
            *id != actor
                && p.alive
                && p.kind == PlayerKind::Major
                && p.envoys.get(&city_state).is_some_and(|&n| n > 0)
        })
        .max_by_key(|(id, _)| {
            (
                crate::diplomacy::effective_envoys(game, *id, city_state),
                std::cmp::Reverse(*id),
            )
        })
        .map(|(id, _)| id);
    let Some(rival) = rival else { return false };
    let envoys = game
        .players
        .get_mut(rival)
        .unwrap()
        .envoys
        .get_mut(&city_state)
        .unwrap();
    *envoys = envoys.saturating_sub(3 + u32::from(rank));
    true
}

pub(super) fn capture_or_kill(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    captor: PlayerId,
    killed: bool,
) {
    if let Some(guard) = game.systems.espionage.pursuit.remove(&id) {
        award_experience(game, guard);
    }
    let science = crate::ordinary_content::spy_capture_science(
        game,
        captor,
        game.systems.espionage.spies[&id].level,
    );
    if science > 0 {
        crate::research::credit_income(rules, game, captor, ResearchKind::Technology, science)
            .expect("valid Chancery research track");
    }
    if killed {
        turns::kill(game, id);
        crate::research_boosts::record(
            game,
            captor,
            crate::research_boosts::Event::Occurred(crate::research_boosts::Historical::SpyKilled),
        );
    } else {
        let spy = game.systems.espionage.spies.get_mut(&id).unwrap();
        spy.status = MissionState::Captured { captor };
        spy.intel.clear();
    }
}
