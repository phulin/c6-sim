use super::*;
use crate::{
    ids::CityId,
    model::{Game, Key, PlayerKind, Terrain},
    rules::{ResourceClass, Ruleset, UnitClass},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RewardCategory {
    Gold,
    Culture,
    Faith,
    Science,
    Diplomacy,
    Military,
    Survivors,
}
/// Semantic applied reward, retained in snapshots; quantities are whole game units.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reward {
    Gold(i32),
    Faith(i32),
    Boosts {
        civic: bool,
        count: u8,
    },
    Technology,
    Relic,
    Envoy,
    Favor(i32),
    GovernorTitle,
    Recon {
        kind: Key,
        city: CityId,
        plot: PlotId,
    },
    Heal,
    Experience(u32),
    Resource {
        kind: Key,
        amount: i32,
    },
    Population {
        city: CityId,
    },
    Builder {
        kind: Key,
        city: CityId,
        plot: PlotId,
    },
    Trader {
        kind: Key,
        city: CityId,
        plot: PlotId,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EligibleReward {
    pub category: RewardCategory,
    pub weight: u32,
    pub reward: Reward,
}

pub fn place_village(game: &mut Game, plot: PlotId) -> Result<(), String> {
    if game.board.get(plot).is_none_or(|p| {
        matches!(
            p.terrain,
            Terrain::Coast | Terrain::Ocean | Terrain::Mountain
        ) || p.city.is_some()
            || p.district.is_some()
            || p.improvement.is_some()
    }) || game.world.camps.contains_key(&plot)
        || game.systems.npc.villages.contains(&plot)
        || game.systems.npc.collections.iter().any(|c| c.plot == plot)
    {
        return Err("invalid tribal village location".into());
    }
    game.systems.npc.villages.insert(plot);
    Ok(())
}
pub fn village_available(game: &Game, id: UnitId, plot: PlotId) -> bool {
    game.systems.npc.villages.contains(&plot)
        && game.units.get(id).is_some_and(|u| {
            game.players
                .get(u.owner)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        })
}
fn city_order(game: &Game, actor: PlayerId, plot: PlotId) -> Vec<CityId> {
    let mut cities: Vec<_> = game
        .cities
        .iter()
        .filter(|(_, c)| c.owner == actor)
        .map(|(id, c)| (game.board.distance(plot, c.plot).unwrap_or(u32::MAX), id))
        .collect();
    cities.sort();
    cities.into_iter().map(|(_, id)| id).collect()
}
fn boost_keys(rules: &Ruleset, game: &Game, actor: PlayerId, civic: bool) -> Vec<Key> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    let (map, completed, boosted) = if civic {
        (&rules.civics, &p.civics, &p.boosted_civics)
    } else {
        (&rules.technologies, &p.technologies, &p.boosted_techs)
    };
    map.iter()
        .filter(|(key, d)| {
            !completed.contains(*key)
                && !boosted.contains(*key)
                && d.era <= p.era.max(game.world.era)
        })
        .map(|(key, _)| key.clone())
        .collect()
}
fn reward_unit(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cities: &[CityId],
    class: UnitClass,
) -> Option<(Key, CityId, PlotId)> {
    let p = game.players.get(actor)?;
    let mut units: Vec<_> = rules
        .units
        .iter()
        .filter(|(key, d)| {
            d.class == class
                && !rules.unique_content.contains_key(*key)
                && d.requirements
                    .technology
                    .as_ref()
                    .is_none_or(|k| p.technologies.contains(k))
                && d.requirements
                    .civic
                    .as_ref()
                    .is_none_or(|k| p.civics.contains(k))
        })
        .collect();
    units.sort_by_key(|(key, d)| std::cmp::Reverse((d.era, d.melee.max(d.ranged), *key)));
    let (key, _) = *units.first()?;
    // The most advanced unlocked recon cannot silently fall back to an obsolete
    // unit because its slots are blocked. Survivor units use their own factories.
    cities.iter().find_map(|city| {
        crate::query::deployment_plot(rules, game, *city, key)
            .map(|plot| (key.clone(), *city, plot))
    })
}
fn civilian_reward(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cities: &[CityId],
    trader: bool,
) -> Option<(Key, CityId, PlotId)> {
    let p = game.players.get(actor)?;
    if trader
        && game
            .units
            .iter()
            .filter(|(_, u)| {
                u.owner == actor && rules.units.get(&u.kind).is_some_and(|d| d.can_trade)
            })
            .count()
            >= crate::query::trade_capacity(rules, game, actor)
    {
        return None;
    }
    let key = rules
        .units
        .iter()
        .find(|(key, d)| {
            !rules.unique_content.contains_key(*key)
                && if trader { d.can_trade } else { d.can_improve }
                && d.requirements
                    .technology
                    .as_ref()
                    .is_none_or(|k| p.technologies.contains(k))
                && d.requirements
                    .civic
                    .as_ref()
                    .is_none_or(|k| p.civics.contains(k))
        })?
        .0;
    cities.iter().find_map(|city| {
        crate::query::deployment_plot(rules, game, *city, key)
            .map(|plot| (key.clone(), *city, plot))
    })
}
fn relic_available(game: &Game, actor: PlayerId, cities: &[CityId]) -> bool {
    game.systems
        .culture
        .works
        .iter()
        .filter(|w| w.kind == crate::culture::WorkKind::Relic)
        .count()
        < 24
        && cities
            .iter()
            .flat_map(|city| crate::culture::slots(game, *city))
            .any(|slot| {
                crate::culture::can_place_work(game, actor, &slot, crate::culture::WorkKind::Relic)
                    && !game.systems.culture.works.iter().enumerate().any(|(i, w)| {
                        !game.systems.culture.destroyed_works.contains(&(i as u32))
                            && w.location == slot
                    })
            })
}
/// Eligible pools are filtered before RNG. A category with no available reward
/// cannot win a draw. No reward requiring an unavailable unit/slot is a no-op.
pub fn eligible_rewards(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: Option<UnitId>,
    plot: PlotId,
) -> Vec<EligibleReward> {
    let Some(p) = game
        .players
        .get(actor)
        .filter(|p| p.alive && p.kind == PlayerKind::Major)
    else {
        return vec![];
    };
    let cities = city_order(game, actor, plot);
    let mut out = vec![];
    let mut add = |category, weight, min_turn, reward| {
        if game.turn >= min_turn {
            out.push(EligibleReward {
                category,
                weight,
                reward,
            });
        }
    };
    if !cities.is_empty() {
        for (amount, weight, turn) in [(40, 55, 0), (75, 30, 20), (120, 15, 40)] {
            add(RewardCategory::Gold, weight, turn, Reward::Gold(amount));
        }
        for (amount, weight, turn) in [(20, 55, 20), (60, 30, 40), (100, 15, 60)] {
            add(RewardCategory::Faith, weight, turn, Reward::Faith(amount));
        }
        if relic_available(game, actor, &cities) {
            add(RewardCategory::Culture, 15, 0, Reward::Relic);
        }
        add(
            RewardCategory::Survivors,
            40,
            0,
            Reward::Population { city: cities[0] },
        );
        if let Some((kind, city, plot)) = civilian_reward(rules, game, actor, &cities, false) {
            add(
                RewardCategory::Survivors,
                35,
                0,
                Reward::Builder { kind, city, plot },
            );
        }
        if let Some((kind, city, plot)) = civilian_reward(rules, game, actor, &cities, true) {
            add(
                RewardCategory::Survivors,
                25,
                15,
                Reward::Trader { kind, city, plot },
            );
        }
        if let Some((kind, city, plot)) = reward_unit(rules, game, actor, &cities, UnitClass::Recon)
        {
            add(
                RewardCategory::Military,
                35,
                0,
                Reward::Recon { kind, city, plot },
            );
        }
        if rules
            .technologies
            .keys()
            .any(|key| crate::query::can_research(rules, p, key, false))
        {
            add(RewardCategory::Science, 15, 50, Reward::Technology);
        }
    }
    for civic in [false, true] {
        let count = boost_keys(rules, game, actor, civic).len();
        let category = if civic {
            RewardCategory::Culture
        } else {
            RewardCategory::Science
        };
        if count > 0 {
            add(category, 55, 0, Reward::Boosts { civic, count: 1 });
        }
        if count > 1 {
            add(category, 30, 30, Reward::Boosts { civic, count: 2 });
        }
    }
    add(RewardCategory::Diplomacy, 40, 0, Reward::Envoy);
    add(RewardCategory::Diplomacy, 45, 30, Reward::Favor(20));
    add(RewardCategory::Diplomacy, 15, 30, Reward::GovernorTitle);
    if let Some(u) = unit
        .and_then(|id| game.units.get(id))
        .filter(|u| u.owner == actor)
    {
        if u.hp < 100 {
            add(RewardCategory::Military, 25, 0, Reward::Heal);
        }
        if rules.units.get(&u.kind).is_some_and(|d| {
            d.class != UnitClass::Civilian
                && d.class != UnitClass::Religious
                && d.class != UnitClass::Support
        }) {
            add(RewardCategory::Military, 20, 0, Reward::Experience(20));
        }
    }
    let cap = crate::ordinary_content::resource_stockpile_capacity(rules, game, actor);
    let resource = rules
        .resources
        .iter()
        .filter(|(key, d)| {
            d.class == ResourceClass::Strategic
                && d.reveal_technology
                    .as_ref()
                    .is_none_or(|t| p.technologies.contains(t))
                && p.resources.get(*key).copied().unwrap_or(0) < cap
        })
        .max_by_key(|(key, d)| {
            (
                d.reveal_technology
                    .as_ref()
                    .and_then(|t| rules.technologies.get(t))
                    .map(|d| d.era)
                    .unwrap_or_default(),
                *key,
            )
        });
    if let Some((kind, _)) = resource {
        add(
            RewardCategory::Military,
            20,
            0,
            Reward::Resource {
                kind: kind.clone(),
                amount: 20.min(cap - p.resources.get(kind).copied().unwrap_or(0)),
            },
        );
    }
    out
}
/// Automatic mechanical random grant. Policy RNG and map RNG are untouched.
pub fn grant_reward(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    unit: Option<UnitId>,
    plot: PlotId,
) -> Result<Reward, String> {
    let candidates = eligible_rewards(rules, game, actor, unit, plot);
    let categories: BTreeSet<_> = candidates.iter().map(|r| r.category).collect();
    if categories.is_empty() {
        return Err("no eligible tribal reward".into());
    }
    let category = *categories
        .iter()
        .nth(game.rng.gameplay.below(categories.len() as u32).unwrap() as usize)
        .unwrap();
    let pool: Vec<_> = candidates
        .iter()
        .filter(|r| r.category == category)
        .collect();
    let mut roll = game
        .rng
        .gameplay
        .below(pool.iter().map(|r| r.weight).sum())
        .unwrap();
    let selected = pool
        .into_iter()
        .find(|r| {
            if roll < r.weight {
                true
            } else {
                roll -= r.weight;
                false
            }
        })
        .unwrap()
        .reward
        .clone();
    apply(rules, game, actor, unit, plot, &selected)?;
    Ok(selected)
}
fn apply(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    unit: Option<UnitId>,
    plot: PlotId,
    reward: &Reward,
) -> Result<(), String> {
    match reward {
        Reward::Gold(n) => {
            let p = game.players.get_mut(actor).unwrap();
            p.gold = p.gold.saturating_add(n.saturating_mul(100));
        }
        Reward::Faith(n) => {
            let p = game.players.get_mut(actor).unwrap();
            p.faith = p.faith.saturating_add(n.saturating_mul(100));
        }
        Reward::Boosts { civic, count } => {
            for _ in 0..*count {
                let keys = boost_keys(rules, game, actor, *civic);
                // A completing boost (e.g. Babylon) may change subsequent eligibility.
                if keys.is_empty() {
                    return Err("reward research pool exhausted".into());
                }
                let key = &keys[game.rng.gameplay.below(keys.len() as u32).unwrap() as usize];
                crate::research::grant_boost(rules, game, actor, key, *civic)?;
            }
        }
        Reward::Technology => {
            let p = game.players.get(actor).unwrap();
            let keys: Vec<_> = rules
                .technologies
                .keys()
                .filter(|k| crate::query::can_research(rules, p, k, false))
                .cloned()
                .collect();
            let key = &keys[game
                .rng
                .gameplay
                .below(keys.len() as u32)
                .ok_or("no available technology")? as usize];
            crate::engine::grant_research(rules, game, actor, key, false)?;
        }
        Reward::Relic => {
            if !crate::culture::create_relic(
                game,
                actor,
                city_order(game, actor, plot).first().copied(),
            ) {
                return Err("relic slot exhausted".into());
            }
        }
        Reward::Envoy => {
            let p = game.players.get_mut(actor).unwrap();
            p.unassigned_envoys = p.unassigned_envoys.saturating_add(1);
        }
        Reward::Favor(n) => {
            let p = game.players.get_mut(actor).unwrap();
            p.diplomatic_favor = p.diplomatic_favor.saturating_add(*n);
        }
        Reward::GovernorTitle => {
            let p = game.players.get_mut(actor).unwrap();
            p.governor_titles = p.governor_titles.saturating_add(1);
        }
        Reward::Recon { kind, plot, .. }
        | Reward::Builder { kind, plot, .. }
        | Reward::Trader { kind, plot, .. } => {
            crate::engine::create_unit(rules, game, actor, kind, *plot);
        }
        Reward::Population { city } => {
            let c = game.cities.get_mut(*city).ok_or("missing reward city")?;
            c.population = c.population.saturating_add(1);
        }
        Reward::Heal => {
            game.units
                .get_mut(unit.ok_or("missing reward unit")?)
                .ok_or("missing reward unit")?
                .hp = 100;
        }
        Reward::Experience(n) => {
            let u = game
                .units
                .get_mut(unit.ok_or("missing reward unit")?)
                .ok_or("missing reward unit")?;
            u.experience = u.experience.saturating_add(*n);
        }
        Reward::Resource { kind, amount } => {
            let stock = game
                .players
                .get_mut(actor)
                .unwrap()
                .resources
                .entry(kind.clone())
                .or_default();
            *stock = stock.saturating_add(*amount);
        }
    }
    Ok(())
}
/// Shared entry/coastal-raid collection. Location legality belongs to the caller;
/// this function owns the one-shot lifecycle and cannot grant twice.
pub fn collect_village(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    plot: PlotId,
) -> Result<Reward, String> {
    if !village_available(game, id, plot) {
        return Err("tribal village is unavailable".into());
    }
    let actor = game.units.get(id).unwrap().owner;
    let reward = grant_reward(rules, game, actor, Some(id), plot)?;
    game.systems.npc.villages.remove(&plot);
    if rules
        .units
        .get(&game.units.get(id).unwrap().kind)
        .is_some_and(|d| d.class == UnitClass::Recon)
    {
        let u = game.units.get_mut(id).unwrap();
        u.experience = u.experience.saturating_add(5);
    }
    game.systems.npc.collections.push(Collection {
        actor,
        plot,
        turn: game.turn,
        reward: reward.clone(),
    });
    Ok(reward)
}
