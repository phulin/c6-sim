//! Mission effects enter the same gameplay stores and transitions as ordinary actions.
use super::*;
use crate::model::DistrictKind;
use crate::{culture::WorkKind, research::ResearchKind};

pub(super) struct Operation {
    pub city: CityId,
    pub owner: PlayerId,
    pub mission: Mission,
    pub district: Option<DistrictId>,
}

pub(super) enum OperationEffect {
    Applied,
    Loot(Loot),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) enum Loot {
    Gold(i64),
    Eureka(String),
    GreatWork(u32),
}

impl Loot {
    pub(super) fn deliver(
        self,
        rules: &Ruleset,
        game: &mut Game,
        actor: PlayerId,
        city: CityId,
        owner: PlayerId,
    ) -> bool {
        let stock = travel::stock(rules);
        if stock && !game.cities.contains(city) {
            return false;
        }
        match self {
            Self::Gold(gold) => {
                if !stock || gold > 0 {
                    deliver_gold(game, actor, city, owner, gold);
                }
                gold > 0
            }
            Self::Eureka(key) => {
                if stock && !rules.technologies.contains_key(&key) {
                    return false;
                }
                crate::research::grant_boost(rules, game, actor, &key, ResearchKind::Technology)
                    .expect("validated stolen Eureka target");
                true
            }
            Self::GreatWork(id) => {
                if !stock {
                    return false;
                }
                if let Some(work) = game.systems.culture.works.get(id as usize)
                    && work.location.city() == Some(city)
                    && !game.systems.culture.destroyed_works.contains(&id)
                    && let Some(slot) = empty_work_slot(game, actor, work.kind)
                {
                    move_stolen_work(game, id, slot);
                }
                true
            }
        }
    }
}

impl Operation {
    pub(super) fn effect(
        &self,
        rules: &Ruleset,
        game: &mut Game,
        id: UnitId,
    ) -> Option<OperationEffect> {
        let spy = &game.systems.espionage.spies[&id];
        let rank = spy.level;
        let actor = spy.owner;
        if self.district.is_some_and(|district| {
            game.districts.get(district).is_none_or(|d| {
                d.city != self.city
                    || if self.mission == Mission::SiphonFunds {
                        !completed_commercial_hub(rules, d)
                    } else {
                        !crate::production::district_operational(d)
                    }
            })
        }) {
            return None;
        }
        let applied = match self.mission {
            Mission::SiphonFunds => {
                let gold = game
                    .systems
                    .espionage
                    .siphon_estimates
                    .get(&id)
                    .copied()
                    .unwrap_or_default();
                return Some(OperationEffect::Loot(Loot::Gold(gold)));
            }
            Mission::StealTechBoost => {
                return choose_stolen_eureka(rules, game, actor, self.owner)
                    .map(|key| OperationEffect::Loot(Loot::Eureka(key)));
            }
            Mission::GreatWorkHeist if travel::stock(rules) => {
                return self.district.and_then(|district| {
                    stealable_works(game, self.city, district)
                        .into_iter()
                        .next()
                        .map(|(id, _)| OperationEffect::Loot(Loot::GreatWork(id)))
                });
            }
            Mission::GreatWorkHeist => self
                .district
                .is_some_and(|d| steal_work(game, actor, self.city, d)),
            Mission::DisruptRocketry => self.district.is_some_and(|id| pillage_district(game, id)),
            Mission::SabotageProduction => {
                self.district.is_some_and(|id| pillage_buildings(game, id))
            }
            Mission::BreachDam => self.district.is_some_and(|d| breach_dam(rules, game, d)),
            Mission::RecruitPartisans => self
                .district
                .is_some_and(|d| recruit_partisans(rules, game, actor, self.city, d)),
            Mission::FomentUnrest => {
                let city = game.cities.get(self.city)?;
                let had_loyalty = city.loyalty_units() > 0;
                crate::diplomacy::change_loyalty(
                    rules,
                    game,
                    self.city,
                    -(20 + 5 * i32::from(rank)),
                );
                // Wonder protection blocks the loss without changing mission success.
                had_loyalty
            }
            Mission::NeutralizeGovernor => {
                let speed = crate::environment::speed_percent(game);
                let turns = if travel::stock(rules) {
                    // The stored rank is zero-based. Mission bonuses affect odds only.
                    let native_level = u64::from(rank) + 1;
                    let speed_q8 = u64::from(speed) * 256 / 100;
                    ((6 + native_level) * speed_q8 / 256) as u32
                } else {
                    duration(7 + u32::from(rank), speed)
                };
                crate::diplomacy::neutralize_governor(rules, game, self.city, turns)
            }
            Mission::FabricateScandal => scandal(rules, game, actor, self.owner, rank),
            Mission::GainSources | Mission::ListeningPost | Mission::Counterspy => false,
        };
        if applied
            && matches!(
                self.mission,
                Mission::DisruptRocketry
                    | Mission::SabotageProduction
                    | Mission::BreachDam
                    | Mission::NeutralizeGovernor
            )
        {
            crate::environment::refresh_city_free_power(rules, game, self.city);
        }
        applied.then_some(OperationEffect::Applied)
    }
}

fn deliver_gold(game: &mut Game, actor: PlayerId, city: CityId, owner: PlayerId, gold: i64) {
    if gold == 0 {
        return;
    }
    let treasury = &mut game.players.get_mut(actor).unwrap().gold;
    let credited = gold.saturating_mul(100);
    treasury.add_cents(credited);
    let debt = game
        .systems
        .espionage
        .siphon_debt
        .entry(city)
        .or_insert(SiphonDebt { owner, gold: 0 });
    debt.gold = debt.gold.saturating_add(gold);
}

pub(super) fn choose_stolen_eureka(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    owner: PlayerId,
) -> Option<String> {
    let attacker = game.players.get(actor).unwrap();
    let defender = game.players.get(owner).unwrap();
    let choices: Vec<_> = defender
        .technologies
        .iter()
        .filter(|key| {
            rules.technologies.contains_key(*key)
                && ResearchKind::Technology.can_receive_boost(attacker, key)
        })
        .cloned()
        .collect();
    let index = game.rng.gameplay.below(choices.len() as u32)?;
    choices.into_iter().nth(index as usize)
}

fn stealable_works(
    game: &Game,
    city: CityId,
    district: DistrictId,
) -> Vec<(u32, &crate::culture::Work)> {
    let district = game.districts.get(district).unwrap();
    let mut works: Vec<_> = game
        .systems
        .culture
        .works
        .iter()
        .enumerate()
        .filter(|(id, work)| {
            work.location.city() == Some(city)
                && work
                    .location
                    .building()
                    .is_some_and(|key| district.building_operational(key))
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
    works
        .into_iter()
        .map(|(id, work)| (id as u32, work))
        .collect()
}

fn empty_work_slot(game: &Game, actor: PlayerId, kind: WorkKind) -> Option<crate::culture::Slot> {
    game.cities
        .iter()
        .filter(|(_, c)| c.owner == actor)
        .flat_map(|(home, _)| crate::culture::slots(game, home))
        .find(|slot| {
            crate::culture::can_place_work(game, actor, slot, kind)
                && !game
                    .systems
                    .culture
                    .works
                    .iter()
                    .enumerate()
                    .any(|(id, work)| {
                        work.location == *slot
                            && !game.systems.culture.destroyed_works.contains(&(id as u32))
                    })
        })
}

fn steal_work(game: &mut Game, actor: PlayerId, city: CityId, district: DistrictId) -> bool {
    let destination = stealable_works(game, city, district)
        .into_iter()
        .find_map(|(id, work)| empty_work_slot(game, actor, work.kind).map(|slot| (id, slot)));
    let Some((id, slot)) = destination else {
        return false;
    };
    move_stolen_work(game, id, slot);
    true
}

fn move_stolen_work(game: &mut Game, id: u32, slot: crate::culture::Slot) {
    game.systems.culture.works[id as usize].location = slot.into();
    game.systems.culture.work_created_turn.insert(id, game.turn);
}

fn pillage_district(game: &mut Game, id: DistrictId) -> bool {
    let Some(district) = game.districts.get_mut(id) else {
        return false;
    };
    district.set_pillaged(true);
    true
}

fn pillage_buildings(game: &mut Game, id: DistrictId) -> bool {
    let Some(district) = game.districts.get_mut(id) else {
        return false;
    };
    district.buildings.pillage_all()
}

fn breach_dam(rules: &Ruleset, game: &mut Game, district: DistrictId) -> bool {
    let plot = game.districts.get(district).unwrap().plot;
    let populations: Vec<_> =
        crate::environment::disaster_footprint(game, crate::environment::DisasterKind::Flood, plot)
            .iter()
            .filter_map(|p| game.board.get(*p)?.city)
            .filter_map(|id| Some((id, game.cities.get(id)?.population)))
            .collect();
    pillage_district(game, district);
    crate::environment::resolve_disaster(
        rules,
        game,
        crate::environment::DisasterKind::Flood,
        plot,
        2,
    );
    for (city, old) in populations {
        if game.cities.get(city).is_some_and(|c| c.population != old) {
            crate::religion::on_population_changed(game, city, old);
        }
    }
    true
}

fn recruit_partisans(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city: CityId,
    district: DistrictId,
) -> bool {
    if !pillage_district(game, district) {
        return false;
    }
    // Earlier spies may already have reconnoitered the city this turn.
    for spy in game.systems.espionage.spies.values_mut().filter(|spy| {
        spy.owner == actor && location(&spy.status).is_some_and(|(host, _)| host == city)
    }) {
        spy.intel
            .retain(|site| site.kind != DistrictKind::Neighborhood);
    }
    let plot = game.districts.get(district).unwrap().plot;
    spawn_partisans(rules, game, plot);
    true
}

fn partisan_kind(rules: &Ruleset, era: Era) -> Option<&str> {
    rules
        .units
        .iter()
        .filter(|(key, def)| {
            def.domain == Domain::Land
                && def.class == UnitClass::AntiCavalry
                && def.era <= era
                && !rules.unique_content.contains_key(*key)
        })
        .max_by_key(|(_, def)| (def.era, def.melee))
        .map(|(key, _)| key.as_str())
}

fn spawn_partisans(rules: &Ruleset, game: &mut Game, plot: PlotId) {
    let Some(barbarian) = crate::npc::barbarian(game) else {
        return;
    };
    let Some(kind) = partisan_kind(rules, game.world.era) else {
        return;
    };
    let slots: Vec<_> = game
        .board
        .neighbors(plot)
        .into_iter()
        .filter(|&plot| {
            game.board
                .get(plot)
                .is_some_and(|p| crate::query::is_passable_land(p) && p.city.is_none())
                && crate::geography::passable(game, plot)
                && !game
                    .units
                    .iter()
                    .any(|(_, unit)| unit.kind != "spy" && unit.plot == plot)
        })
        .collect();
    if slots.is_empty() {
        return;
    }
    let count = 2 + game.rng.gameplay.below(3).unwrap() as usize;
    for plot in slots.into_iter().take(count) {
        crate::engine::create_unit(rules, game, barbarian, kind, plot);
    }
}

fn scandal(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city_state: PlayerId,
    rank: u8,
) -> bool {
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
    crate::diplomacy::remove_city_state_envoys(rules, game, rival, city_state, 3 + u32::from(rank));
    true
}

pub(super) fn capture_or_kill(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    captor: PlayerId,
    killed: bool,
) {
    if let Some(guard) = game
        .systems
        .espionage
        .pursuit
        .remove(&id)
        .and_then(|pursuit| pursuit.counterspy())
    {
        award_experience(rules, game, guard);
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
    let stock_escape = travel::stock(rules)
        && matches!(
            game.systems.espionage.spies[&id].status,
            MissionState::EscapeChoice { .. }
        );
    if killed
        || !stock_escape
            && game
                .players
                .get(captor)
                .is_some_and(|p| p.kind != PlayerKind::Major)
    {
        crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, id);
        crate::research_boosts::record(
            game,
            captor,
            crate::research_boosts::Event::Occurred(crate::research_boosts::Historical::SpyKilled),
        );
    } else {
        let spy = game.systems.espionage.spies.get_mut(&id).unwrap();
        spy.status = MissionState::Captured { captor };
        spy.intel.clear();
        game.systems.espionage.stock_escape_plots.remove(&id);
        if travel::stock(rules) {
            spy.promotion_pending = false;
            spy.promotion_offers.clear();
            game.systems.espionage.stock_experience.remove(&id);
        }
        send_off_map(rules, game, id);
    }
}
