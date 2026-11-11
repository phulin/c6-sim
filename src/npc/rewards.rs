use super::*;
use crate::ids::PlayerId;
use crate::{
    model::{Game, Key, PlayerKind},
    research::ResearchKind,
    rules::{ResourceClass, Ruleset, UnitClass},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Category {
    Gold,
    Culture,
    Faith,
    Science,
    Diplomacy,
    Military,
    Survivors,
}

/// Applied outcome. Currency quantities are hundredths, as in the player ledger.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reward {
    Gold(i32),
    Faith(i32),
    Eurekas(Vec<Key>),
    Inspirations(Vec<Key>),
    Technology(Key),
    Relic,
    Envoy,
    Favor(i32),
    GovernorTitle,
    Unit { id: UnitId, kind: Key },
    Heal { unit: UnitId },
    Experience { unit: UnitId, amount: u32 },
    Resource { kind: Key, amount: i32 },
    Population { city: CityId },
}

enum Grant {
    Fixed(Reward),
    Boost { kind: ResearchKind, count: usize },
    Technology,
    Relic { preferred_city: CityId },
    Unit { kind: Key, plot: PlotId },
}

pub fn place_village(game: &mut Game, plot: PlotId) -> Result<(), String> {
    if !super::camps::open_land(game, plot) || game.units.iter().any(|(_, u)| u.plot == plot) {
        return Err("invalid tribal village location".into());
    }
    game.systems.npc.villages.insert(plot);
    Ok(())
}

pub fn village_available(game: &Game, id: UnitId, plot: PlotId) -> bool {
    game.systems.npc.villages.contains(&plot)
        && game.units.get(id).is_some_and(|u| {
            u.hp > 0
                && game
                    .players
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

fn boost_keys(rules: &Ruleset, game: &Game, actor: PlayerId, kind: ResearchKind) -> Vec<Key> {
    let p = game.players.get(actor).expect("validated reward recipient");
    kind.definitions(rules)
        .iter()
        .filter(|(key, d)| kind.can_receive_boost(p, key) && d.era <= p.era.max(game.world.era))
        .map(|(key, _)| key.clone())
        .collect()
}

fn free_technologies(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Key> {
    let p = game.players.get(actor).expect("validated reward recipient");
    rules
        .technologies
        .keys()
        .filter(|k| {
            !ResearchKind::Technology.completed(p, k)
                && ResearchKind::Technology.available(rules, p, k)
        })
        .cloned()
        .collect()
}

fn reward_unit(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cities: &[CityId],
    family: &str,
) -> Option<Grant> {
    let p = game.players.get(actor)?;
    if family == "trader"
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
    let (key, _) = rules
        .units
        .iter()
        .filter(|(key, d)| {
            (if family == "recon" {
                d.class == UnitClass::Recon
            } else {
                key.as_str() == family
            }) && !rules.unique_content.contains_key(*key)
                && d.requirements
                    .technology
                    .as_ref()
                    .is_none_or(|k| p.technologies.contains(k))
                && d.requirements
                    .civic
                    .as_ref()
                    .is_none_or(|k| p.civics.contains(k))
        })
        .max_by_key(|(key, d)| (d.era, d.melee.max(d.ranged), std::cmp::Reverse(*key)))?;
    cities.iter().find_map(|city| {
        crate::query::deployment_plot(rules, game, *city, key).map(|plot| Grant::Unit {
            kind: key.clone(),
            plot,
        })
    })
}

fn eligible_rewards(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
) -> BTreeMap<Category, Vec<(u32, Grant)>> {
    use {Category::*, Grant::Fixed};
    let p = game.players.get(actor).expect("validated reward recipient");
    let cities = city_order(game, actor, plot);
    let speed = crate::environment::speed_percent(game);
    let mut out = BTreeMap::<_, Vec<_>>::new();
    let mut add = |category, weight, minimum_turn, grant| {
        if u64::from(game.turn) * 100 >= u64::from(speed) * u64::from(minimum_turn) {
            out.entry(category).or_default().push((weight, grant));
        }
    };
    if let Some(&city) = cities.first() {
        for (amount, weight, turn) in [(40i32, 55, 0u32), (75, 30, 20), (120, 15, 40)] {
            add(
                Gold,
                weight,
                turn,
                Fixed(Reward::Gold(amount.saturating_mul(speed as i32))),
            );
        }
        for (amount, weight, turn) in [(20i32, 55, 20u32), (60, 30, 40), (100, 15, 60)] {
            add(
                Faith,
                weight,
                turn,
                Fixed(Reward::Faith(amount.saturating_mul(speed as i32))),
            );
        }
        if crate::culture::can_create_relic(game, actor, Some(city)) {
            add(
                Culture,
                15,
                0,
                Grant::Relic {
                    preferred_city: city,
                },
            );
        }
        add(Survivors, 40, 0, Fixed(Reward::Population { city }));
        if let Some(grant) = reward_unit(rules, game, actor, &cities, "builder") {
            add(Survivors, 35, 0, grant);
        }
        if let Some(grant) = reward_unit(rules, game, actor, &cities, "trader") {
            add(Survivors, 25, 15, grant);
        }
        if let Some(grant) = reward_unit(rules, game, actor, &cities, "recon") {
            add(Military, 35, 0, grant);
        }
        if !free_technologies(rules, game, actor).is_empty() {
            add(Science, 15, 50, Grant::Technology);
        }
    }
    for kind in ResearchKind::ALL {
        let category = match kind {
            ResearchKind::Civic => Culture,
            ResearchKind::Technology if cities.is_empty() => continue,
            ResearchKind::Technology => Science,
        };
        let available = boost_keys(rules, game, actor, kind).len();
        for (count, weight, turn) in [(1, 55, 0), (2, 30, 30)] {
            if available >= count {
                add(category, weight, turn, Grant::Boost { kind, count });
            }
        }
    }
    add(Diplomacy, 40, 0, Fixed(Reward::Envoy));
    add(Diplomacy, 45, 30, Fixed(Reward::Favor(20)));
    add(Diplomacy, 15, 30, Fixed(Reward::GovernorTitle));
    let u = game.units.get(unit).expect("validated reward unit");
    if u.hp < 100 {
        add(Military, 25, 0, Fixed(Reward::Heal { unit }));
    }
    if rules.units.get(&u.kind).is_some_and(|d| {
        d.melee > 0
            && !matches!(
                d.class,
                UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
            )
    }) {
        add(
            Military,
            20,
            0,
            Fixed(Reward::Experience { unit, amount: 20 }),
        );
    }
    let resource = rules
        .resources
        .iter()
        .filter(|(_, d)| {
            d.class == ResourceClass::Strategic
                && d.reveal_technology
                    .as_ref()
                    .is_none_or(|t| p.technologies.contains(t))
        })
        .max_by_key(|(key, d)| {
            (
                d.reveal_technology
                    .as_ref()
                    .and_then(|t| rules.technologies.get(t))
                    .map(|t| t.era),
                *key,
            )
        });
    if let Some((kind, _)) = resource {
        let cap = crate::ordinary_content::resource_stockpile_capacity(rules, game, actor);
        let amount = cap
            .saturating_sub(p.resources.get(kind).copied().unwrap_or(0))
            .min(20);
        if amount > 0 {
            add(
                Military,
                20,
                0,
                Fixed(Reward::Resource {
                    kind: kind.clone(),
                    amount,
                }),
            );
        }
    }
    out
}

/// Automatic shared reward for the first village visitor and Epic Quest.
pub fn grant_reward(
    rules: &Ruleset,
    game: &mut Game,
    unit: UnitId,
    plot: PlotId,
) -> Option<Reward> {
    let actor = game.units.get(unit).filter(|u| u.hp > 0)?.owner;
    if !game
        .players
        .get(actor)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        || game.board.get(plot).is_none()
    {
        return None;
    }
    let pools = eligible_rewards(rules, game, actor, unit, plot);
    let category = game
        .rng
        .gameplay
        .below(pools.len() as u32)
        .expect("envoy eligible") as usize;
    let pool = pools.into_values().nth(category).unwrap();
    let mut roll = game
        .rng
        .gameplay
        .below(pool.iter().map(|(weight, _)| weight).sum())
        .unwrap();
    let (_, grant) = pool
        .into_iter()
        .find(|(weight, _)| {
            if roll < *weight {
                true
            } else {
                roll -= *weight;
                false
            }
        })
        .unwrap();
    Some(apply(rules, game, actor, grant))
}

fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, grant: Grant) -> Reward {
    match grant {
        Grant::Fixed(reward) => {
            apply_fixed(rules, game, actor, &reward);
            reward
        }
        Grant::Boost { kind, count } => {
            let mut keys = boost_keys(rules, game, actor, kind);
            let mut granted = Vec::with_capacity(count);
            for _ in 0..count {
                let index = game.rng.gameplay.below(keys.len() as u32).unwrap() as usize;
                let key = keys.remove(index);
                crate::research::grant_boost(rules, game, actor, &key, kind)
                    .expect("preflighted village boost");
                granted.push(key);
            }
            match kind {
                ResearchKind::Technology => Reward::Eurekas(granted),
                ResearchKind::Civic => Reward::Inspirations(granted),
            }
        }
        Grant::Technology => {
            let keys = free_technologies(rules, game, actor);
            let index = game.rng.gameplay.below(keys.len() as u32).unwrap() as usize;
            let key = &keys[index];
            crate::engine::grant_research(rules, game, actor, key, false)
                .expect("preflighted village technology");
            Reward::Technology(key.clone())
        }
        Grant::Relic { preferred_city } => {
            assert!(
                crate::culture::create_relic(game, actor, Some(preferred_city)),
                "preflighted village relic"
            );
            Reward::Relic
        }
        Grant::Unit { kind, plot } => {
            let id = crate::engine::create_unit(rules, game, actor, &kind, plot);
            Reward::Unit { id, kind }
        }
    }
}

fn apply_fixed(rules: &Ruleset, game: &mut Game, actor: PlayerId, reward: &Reward) {
    let p = game
        .players
        .get_mut(actor)
        .expect("validated reward recipient");
    match reward {
        Reward::Gold(amount) => p.gold = p.gold.saturating_add(*amount),
        Reward::Faith(amount) => p.faith = p.faith.saturating_add(*amount),
        Reward::Envoy => p.unassigned_envoys = p.unassigned_envoys.saturating_add(1),
        Reward::Favor(amount) => p.diplomatic_favor = p.diplomatic_favor.saturating_add(*amount),
        Reward::GovernorTitle => p.governor_titles = p.governor_titles.saturating_add(1),
        Reward::Resource { kind, amount } => {
            let stock = p.resources.entry(kind.clone()).or_default();
            *stock = stock.saturating_add(*amount);
        }
        Reward::Population { city } => {
            let c = game.cities.get_mut(*city).expect("preflighted reward city");
            let old = c.population;
            c.population = old.saturating_add(1);
            crate::city_economy::assign_citizens(rules, game, *city);
            crate::religion::on_population_changed(game, *city, old);
        }
        Reward::Heal { unit } => game.units.get_mut(*unit).expect("preflighted unit").hp = 100,
        Reward::Experience { unit, amount } => {
            let u = game.units.get_mut(*unit).expect("preflighted unit");
            u.experience = u.experience.saturating_add(*amount);
        }
        _ => unreachable!("reward has its own grant path"),
    }
}

/// Claim a village once. Entry and a validated coastal raid share this effect.
pub fn collect_village(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    plot: PlotId,
) -> Option<Reward> {
    if !village_available(game, id, plot) {
        return None;
    }
    let reward = grant_reward(rules, game, id, plot).expect("validated village visitor");
    game.systems.npc.villages.remove(&plot);
    let unit = game.units.get_mut(id).unwrap();
    if rules
        .units
        .get(&unit.kind)
        .is_some_and(|d| d.class == UnitClass::Recon)
    {
        unit.experience = unit.experience.saturating_add(5);
    }
    Some(reward)
}
