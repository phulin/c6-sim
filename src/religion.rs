//! Deterministic, approximate religion rules; see docs/religion.md for scope.
mod beliefs;
use crate::{ids::*, model::*, rules::Ruleset, yields::Yields};
pub use beliefs::{Belief, Category, beliefs, install_rules, unsupported_beliefs};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub inquisitions: BTreeSet<ReligionId>,
    pub converted: BTreeSet<(ReligionId, CityId)>,
    #[serde(default)]
    pub dar_e_mehr_since: BTreeMap<CityId, Era>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    SelectPantheon {
        belief: String,
    },
    Found {
        prophet: UnitId,
        city: CityId,
        name: String,
        founder: String,
        follower: String,
    },
    Evangelize {
        apostle: UnitId,
        belief: String,
    },
    LaunchInquisition {
        apostle: UnitId,
    },
    Spread {
        unit: UnitId,
        city: CityId,
    },
    RemoveHeresy {
        unit: UnitId,
        city: CityId,
    },
    Heal {
        guru: UnitId,
    },
    TheologicalCombat {
        attacker: UnitId,
        defender: UnitId,
    },
    Purchase {
        city: CityId,
        kind: String,
    },
}
fn definition(key: &str) -> Option<Belief> {
    beliefs().into_iter().find(|b| b.key == key)
}
fn has(game: &Game, religion: ReligionId, key: &str) -> bool {
    game.world
        .religions
        .get(religion)
        .is_some_and(|r| r.beliefs.contains(key))
}
fn available(rules: &Ruleset, game: &Game, key: &str, category: Category) -> bool {
    rules.beliefs.contains_key(key)
        && definition(key).is_some_and(|b| b.category == category)
        && !game
            .world
            .religions
            .iter()
            .any(|(_, r)| r.beliefs.contains(key))
        && !game
            .players
            .iter()
            .any(|(_, p)| p.pantheon.as_deref() == Some(key))
}
pub fn majority(city: &City) -> Option<ReligionId> {
    city.religion_followers
        .iter()
        .find_map(|(&id, &n)| (n > city.population / 2).then_some(id))
}
fn near(game: &Game, a: PlotId, b: PlotId, radius: u32) -> bool {
    game.board.distance(a, b).is_some_and(|n| n <= radius)
}
fn building(game: &Game, city: CityId, key: &str) -> bool {
    game.cities.get(city).is_some_and(|c| {
        c.districts.iter().any(|id| {
            game.districts
                .get(*id)
                .is_some_and(|d| !d.pillaged && d.buildings.contains(key))
        })
    })
}
fn holy_site(game: &Game, city: CityId) -> bool {
    game.cities.get(city).is_some_and(|c| {
        c.districts.iter().any(|id| {
            game.districts
                .get(*id)
                .is_some_and(|d| d.kind == "holy_site" && !d.pillaged)
        })
    })
}
fn unit<'a>(
    game: &'a Game,
    actor: PlayerId,
    id: UnitId,
    kind: Option<&str>,
) -> Result<&'a Unit, String> {
    game.units
        .get(id)
        .filter(|u| u.owner == actor && u.hp > 0 && kind.is_none_or(|k| u.kind == k))
        .ok_or_else(|| "owned living religious unit required".into())
}
pub fn purchase_cost(game: &Game, city: CityId, kind: &str) -> Option<i32> {
    let religion = majority(game.cities.get(city)?)?;
    let base = match kind {
        "missionary" => 15000,
        "apostle" => 40000,
        "guru" => 10000,
        "inquisitor" => 10000,
        _ => return None,
    };
    Some(if has(game, religion, "holy_order") {
        base * 70 / 100
    } else {
        base
    })
}
pub fn purchase_allowed(
    _rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
    kind: &str,
) -> Result<(), String> {
    let c = game
        .cities
        .get(city)
        .filter(|c| c.owner == actor)
        .ok_or("owned city required")?;
    let religion = majority(c).ok_or("city requires a majority religion")?;
    if !holy_site(game, city)
        || !building(
            game,
            city,
            if kind == "missionary" {
                "shrine"
            } else {
                "temple"
            },
        )
    {
        return Err("active Holy Site and shrine/temple required".into());
    }
    if kind == "inquisitor" && !game.systems.religion.inquisitions.contains(&religion) {
        return Err("religion has not launched an inquisition".into());
    }
    let cost = purchase_cost(game, city, kind).ok_or("unsupported religious unit")?;
    if game.players.get(actor).is_none_or(|p| p.faith < cost) {
        return Err("insufficient faith".into());
    }
    if game.units.iter().any(|(_, u)| {
        u.plot == c.plot
            && matches!(
                u.kind.as_str(),
                "missionary" | "apostle" | "guru" | "inquisitor"
            )
    }) {
        return Err("religious unit occupies city".into());
    }
    Ok(())
}
pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    let p = game
        .players
        .get(actor)
        .filter(|p| p.alive && p.kind == PlayerKind::Major)
        .ok_or("living major player required")?;
    match cmd {
        Command::SelectPantheon { belief } => {
            if matches!(belief.as_str(), "religious_settlements" | "fertility_rites") {
                let kind = if belief == "religious_settlements" {
                    "settler"
                } else {
                    "builder"
                };
                let city = p.capital.ok_or("pantheon reward requires a capital")?;
                if crate::query::deployment_plot(rules, game, city, kind).is_none() {
                    return Err("no legal capital deployment for pantheon reward".into());
                }
            }
            if p.pantheon.is_some()
                || p.faith < 2500
                || !available(rules, game, belief, Category::Pantheon)
            {
                return Err(
                    "pantheon requires 25 faith and an unclaimed supported pantheon".into(),
                );
            }
        }
        Command::Found {
            prophet,
            city,
            name,
            founder,
            follower,
        } => {
            let u = unit(game, actor, *prophet, Some("great_prophet"))?;
            let c = game
                .cities
                .get(*city)
                .filter(|c| c.owner == actor)
                .ok_or("owned city required")?;
            let on_site = c.districts.iter().any(|id| {
                game.districts
                    .get(*id)
                    .is_some_and(|d| d.kind == "holy_site" && !d.pillaged && d.plot == u.plot)
            });
            let cap = (game
                .players
                .iter()
                .filter(|(_, p)| p.kind == PlayerKind::Major)
                .count()
                / 2
                + 1)
            .min(7);
            if p.pantheon.is_none()
                || p.religion.is_some()
                || !on_site
                || game.world.religions.len() >= cap
                || name.trim().is_empty()
                || name.len() > 80
                || game.world.religions.iter().any(|(_, r)| r.name == *name)
                || !available(rules, game, founder, Category::Founder)
                || !available(rules, game, follower, Category::Follower)
            {
                return Err("founding requires prophet at Holy Site, pantheon, religion slot and explicit unclaimed founder/follower beliefs".into());
            }
        }
        Command::Evangelize { apostle, belief } => {
            let u = unit(game, actor, *apostle, Some("apostle"))?;
            let id = u.religion.ok_or("unit has no religion")?;
            let r = game.world.religions.get(id).ok_or("unknown religion")?;
            let b = definition(belief).ok_or("unsupported belief")?;
            if r.founder != actor
                || u.charges < 3
                || !matches!(b.category, Category::Worship | Category::Enhancer)
                || !available(rules, game, belief, b.category)
                || r.beliefs
                    .iter()
                    .any(|key| definition(key).is_some_and(|x| x.category == b.category))
            {
                return Err("evangelize requires founder apostle with three charges and an unfilled belief category".into());
            }
        }
        Command::LaunchInquisition { apostle } => {
            let u = unit(game, actor, *apostle, Some("apostle"))?;
            let id = u.religion.ok_or("unit has no religion")?;
            if u.charges < 3
                || game
                    .world
                    .religions
                    .get(id)
                    .is_none_or(|r| r.founder != actor)
                || game.systems.religion.inquisitions.contains(&id)
            {
                return Err("founder apostle with three charges required".into());
            }
        }
        Command::Spread { unit: id, city } | Command::RemoveHeresy { unit: id, city } => {
            let u = unit(game, actor, *id, None)?;
            let c = game.cities.get(*city).ok_or("unknown city")?;
            let allowed = if matches!(cmd, Command::RemoveHeresy { .. }) {
                u.kind == "inquisitor" && c.owner == actor
            } else {
                matches!(u.kind.as_str(), "missionary" | "apostle")
            };
            if !allowed
                || u.religion.is_none()
                || u.charges == 0
                || u.movement <= 0
                || !near(game, u.plot, c.plot, 1)
                || !p.visible.contains(&c.plot)
            {
                return Err("visible adjacent city and religious charge required".into());
            }
        }
        Command::Heal { guru } => {
            let u = unit(game, actor, *guru, Some("guru"))?;
            if u.charges == 0
                || u.movement <= 0
                || !game.units.iter().any(|(_, v)| {
                    v.religion == u.religion && v.hp < 100 && near(game, u.plot, v.plot, 1)
                })
            {
                return Err("guru requires charge and nearby damaged unit of same religion".into());
            }
        }
        Command::TheologicalCombat { attacker, defender } => {
            let a = unit(game, actor, *attacker, None)?;
            let b = game.units.get(*defender).ok_or("unknown defender")?;
            let inquisitor_ok = a.kind == "inquisitor"
                && game
                    .board
                    .get(a.plot)
                    .is_some_and(|p| p.owner == Some(actor));
            if !(a.kind == "apostle" || inquisitor_ok)
                || a.attacks_remaining == 0
                || a.movement <= 0
                || a.religion.is_none()
                || b.hp <= 0
                || b.religion.is_none()
                || a.religion == b.religion
                || a.owner == b.owner
                || !matches!(
                    b.kind.as_str(),
                    "missionary" | "apostle" | "guru" | "inquisitor"
                )
                || !near(game, a.plot, b.plot, 1)
                || !p.visible.contains(&b.plot)
            {
                return Err("adjacent visible opposing religious unit and apostle/inquisitor attack required".into());
            }
        }
        Command::Purchase { city, kind } => purchase_allowed(rules, game, actor, *city, kind)?,
    }
    Ok(())
}
fn remove_unit(game: &mut Game, id: UnitId) {
    if let Some(u) = game.units.remove(id)
        && let Some(p) = game.players.get_mut(u.owner)
    {
        p.units.retain(|&i| i != id);
    }
}
fn charge(game: &mut Game, id: UnitId) {
    let u = game.units.get_mut(id).unwrap();
    u.charges -= 1;
    u.movement = 0;
    if u.charges == 0 {
        remove_unit(game, id);
    }
}
/// Largest-remainder proportional followers with a persistent secular pressure baseline.
/// This is a documented approximation, independent of capture owner and stable on growth.
pub fn recompute_followers(city: &mut City) {
    city.religious_pressure.retain(|_, p| *p > 0);
    let total = 100i64
        + city
            .religious_pressure
            .values()
            .map(|&p| i64::from(p))
            .sum::<i64>();
    let pop = i64::from(city.population);
    let mut pieces: Vec<_> = city
        .religious_pressure
        .iter()
        .map(|(&id, &p)| {
            (
                Some(id),
                pop * i64::from(p) / total,
                pop * i64::from(p) % total,
            )
        })
        .collect();
    pieces.push((None, pop * 100 / total, pop * 100 % total));
    let assigned: i64 = pieces.iter().map(|x| x.1).sum();
    pieces.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    for x in pieces.iter_mut().take((pop - assigned) as usize) {
        x.1 += 1;
    }
    city.religion_followers = pieces
        .into_iter()
        .filter_map(|(id, n, _)| id.map(|id| (id, n as u32)))
        .collect();
}
fn pressure(game: &mut Game, city: CityId, religion: ReligionId, amount: i32, remove_percent: i32) {
    let c = game.cities.get_mut(city).unwrap();
    for (&id, p) in &mut c.religious_pressure {
        if id != religion {
            *p = (*p as i64 * i64::from(100 - remove_percent) / 100) as i32;
        }
    }
    let entry = c.religious_pressure.entry(religion).or_default();
    *entry = entry.saturating_add(amount).max(0);
    recompute_followers(c);
    if majority(c) == Some(religion)
        && game.systems.religion.converted.insert((religion, city))
        && let Some(founder) = game.world.religions.get(religion).map(|r| r.founder)
    {
        crate::environment::religion_converted(game, founder, city);
        if has(game, religion, "religious_unity") {
            let owner = game.cities.get(city).unwrap().owner;
            if game
                .players
                .get(owner)
                .is_some_and(|p| p.kind == PlayerKind::CityState)
            {
                *game
                    .players
                    .get_mut(founder)
                    .unwrap()
                    .envoys
                    .entry(owner)
                    .or_default() += 1;
            }
        }
    }
}
pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    // Defense in depth for direct library callers: failed commands are atomic.
    if let Err(error) = validate(rules, game, actor, &cmd) {
        return vec![format!("rejected religion command: {error}")];
    }
    match cmd {
        Command::SelectPantheon { belief } => {
            if matches!(belief.as_str(), "religious_settlements" | "fertility_rites") {
                let kind = if belief == "religious_settlements" {
                    "settler"
                } else {
                    "builder"
                };
                let city = game.players.get(actor).unwrap().capital.unwrap();
                let plot = crate::query::deployment_plot(rules, game, city, kind).unwrap();
                let def = &rules.units[kind];
                let charges = def
                    .charges
                    .saturating_add(crate::civilization::unit_charge_bonus(
                        rules,
                        game.players.get(actor).unwrap(),
                        kind,
                    ))
                    .saturating_add(crate::environment::unit_charge_bonus(game, actor, kind))
                    .saturating_add(if def.can_improve {
                        crate::diplomacy::builder_charges(game, city)
                    } else {
                        0
                    });
                let id = game.units.insert(Unit {
                    owner: actor,
                    kind: kind.into(),
                    plot,
                    hp: 100,
                    movement: def.movement,
                    attacks_remaining: 1,
                    charges,
                    ..Default::default()
                });
                game.players.get_mut(actor).unwrap().units.push(id);
                if let Some(stats) = crate::query::unit_stats(rules, game, id) {
                    game.units.get_mut(id).unwrap().movement = stats.movement;
                }
            }
            let p = game.players.get_mut(actor).unwrap();
            p.faith -= 2500;
            p.pantheon = Some(belief);
        }
        Command::Found {
            prophet,
            city,
            name,
            founder,
            follower,
        } => {
            let pantheon = game.players.get(actor).unwrap().pantheon.clone().unwrap();
            let id = game.world.religions.insert(Religion {
                founder: actor,
                name,
                beliefs: [pantheon, founder, follower].into(),
                holy_city: Some(city),
            });
            game.players.get_mut(actor).unwrap().religion = Some(id);
            let cities: Vec<_> = game
                .cities
                .iter()
                .filter(|(cid, c)| c.owner == actor && (*cid == city || holy_site(game, *cid)))
                .map(|(id, _)| id)
                .collect();
            for cid in cities {
                pressure(game, cid, id, 1000, 100);
            }
            remove_unit(game, prophet);
        }
        Command::Evangelize { apostle, belief } => {
            let id = game.units.get(apostle).unwrap().religion.unwrap();
            game.world
                .religions
                .get_mut(id)
                .unwrap()
                .beliefs
                .insert(belief);
            remove_unit(game, apostle);
        }
        Command::LaunchInquisition { apostle } => {
            game.systems
                .religion
                .inquisitions
                .insert(game.units.get(apostle).unwrap().religion.unwrap());
            remove_unit(game, apostle);
        }
        Command::Spread { unit, city } => {
            let u = game.units.get(unit).unwrap().clone();
            let id = u.religion.unwrap();
            let strength = u.religious_strength.max(1) * u.hp / 100;
            pressure(
                game,
                city,
                id,
                strength * 2,
                if u.kind == "apostle" { 25 } else { 10 },
            );
            if majority(game.cities.get(city).unwrap()) == Some(id) {
                game.systems.religion.converted.insert((id, city));
            }
            charge(game, unit);
        }
        Command::RemoveHeresy { unit, city } => {
            let id = game.units.get(unit).unwrap().religion.unwrap();
            pressure(game, city, id, 100, 75);
            charge(game, unit);
        }
        Command::Heal { guru } => {
            let u = game.units.get(guru).unwrap().clone();
            let ids: Vec<_> = game
                .units
                .iter()
                .filter(|(_, v)| v.religion == u.religion && near(game, u.plot, v.plot, 1))
                .map(|(id, _)| id)
                .collect();
            for id in ids {
                let v = game.units.get_mut(id).unwrap();
                v.hp = (v.hp + 40).min(100);
            }
            charge(game, guru);
        }
        Command::TheologicalCombat { attacker, defender } => {
            let a = game.units.get(attacker).unwrap().clone();
            let b = game.units.get(defender).unwrap().clone();
            let strength = |u: &Unit| {
                u.religious_strength - (100 - u.hp) / 10
                    + if u.promotions.contains("debater") {
                        20
                    } else {
                        0
                    }
            };
            let delta = strength(&a) + strength_bonus(rules, game, &a)
                - strength(&b)
                - strength_bonus(rules, game, &b);
            let roll = game.rng.gameplay.below(11).unwrap() as i32 - 5;
            let damage = (30 + delta + roll).clamp(5, 95);
            let retaliation = (30 - delta - roll).clamp(5, 95);
            {
                let u = game.units.get_mut(attacker).unwrap();
                u.hp -= retaliation;
                u.attacks_remaining -= 1;
                u.movement = 0;
            }
            game.units.get_mut(defender).unwrap().hp -= damage;
            for (id, loser, winner) in [(attacker, &a, &b), (defender, &b, &a)] {
                if game.units.get(id).is_some_and(|u| u.hp <= 0) {
                    let lost = loser.religion.unwrap();
                    let won = winner.religion.unwrap();
                    let cities: Vec<_> = game
                        .cities
                        .iter()
                        .filter(|(_, c)| near(game, c.plot, loser.plot, 10))
                        .map(|(id, _)| id)
                        .collect();
                    for city in cities {
                        if !has(game, lost, "monastic_isolation") {
                            let c = game.cities.get_mut(city).unwrap();
                            let p = c.religious_pressure.entry(lost).or_default();
                            *p = (*p - 250).max(0);
                        }
                        pressure(game, city, won, 250, 0);
                    }
                    remove_unit(game, id);
                }
            }
        }
        Command::Purchase { city, kind } => {
            let cost = purchase_cost(game, city, &kind).unwrap();
            let c = game.cities.get(city).unwrap();
            let religion = majority(c).unwrap();
            let plot = c.plot;
            let mut charges = if kind == "guru" {
                3
            } else {
                rules.units.get(&kind).map_or(3, |d| d.charges)
            };
            charges = charges
                .saturating_add(crate::civilization::unit_charge_bonus(
                    rules,
                    game.players.get(actor).unwrap(),
                    &kind,
                ))
                .saturating_add(crate::environment::unit_charge_bonus(game, actor, &kind));
            if matches!(kind.as_str(), "missionary" | "apostle") && building(game, city, "mosque") {
                charges += 1;
            }
            let strength = match kind.as_str() {
                "apostle" => 110,
                "missionary" => 100,
                "inquisitor" => 75,
                _ => 90,
            };
            let movement = rules.units.get(&kind).map_or(4, |d| d.movement);
            let id = game.units.insert(Unit {
                owner: actor,
                kind,
                plot,
                hp: 100,
                movement,
                attacks_remaining: 1,
                charges,
                religion: Some(religion),
                religious_strength: strength,
                ..Default::default()
            });
            let p = game.players.get_mut(actor).unwrap();
            p.faith -= cost;
            p.units.push(id);
            if let Some(stats) = crate::query::unit_stats(rules, game, id) {
                game.units.get_mut(id).unwrap().movement = stats.movement;
            }
        }
    }
    vec!["religion command completed".into()]
}
pub fn on_round(_rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let sources: Vec<_> = game
        .cities
        .iter()
        .filter_map(|(id, c)| majority(c).map(|r| (id, c.plot, r)))
        .collect();
    let cities: Vec<_> = game.cities.ids().collect();
    for city in cities {
        let plot = game.cities.get(city).unwrap().plot;
        for &(source, origin, religion) in &sources {
            let range = if has(game, religion, "itinerant_preachers") {
                13
            } else {
                10
            };
            if source != city && near(game, origin, plot, range) {
                let amount = if has(game, religion, "scripture") {
                    5
                } else {
                    4
                };
                let amount =
                    amount * crate::diplomacy::religious_pressure_percent(game, source) / 100;
                pressure(game, city, religion, amount, 0);
            }
        }
        recompute_followers(game.cities.get_mut(city).unwrap());
    }
    vec![]
}
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    let mut out = vec![];
    for b in beliefs() {
        if b.category == Category::Pantheon {
            out.push(Command::SelectPantheon {
                belief: b.key.into(),
            });
        }
    }
    let founders: Vec<_> = beliefs()
        .into_iter()
        .filter(|b| b.category == Category::Founder && available(rules, game, b.key, b.category))
        .collect();
    let followers: Vec<_> = beliefs()
        .into_iter()
        .filter(|b| b.category == Category::Follower && available(rules, game, b.key, b.category))
        .collect();
    for &id in &p.units {
        let Some(u) = game.units.get(id) else {
            continue;
        };
        if !matches!(
            u.kind.as_str(),
            "great_prophet" | "missionary" | "apostle" | "inquisitor" | "guru"
        ) || u.owner != actor
            || u.hp <= 0
        {
            continue;
        }
        if u.kind == "great_prophet" {
            for &city in &p.cities {
                for a in &founders {
                    for b in &followers {
                        out.push(Command::Found {
                            prophet: id,
                            city,
                            name: format!("Religion {}", actor.0),
                            founder: a.key.into(),
                            follower: b.key.into(),
                        });
                    }
                }
            }
        }
        if u.kind == "great_prophet" {
            continue;
        }
        if u.kind == "apostle" && u.charges >= 3 {
            out.push(Command::LaunchInquisition { apostle: id });
            for b in beliefs() {
                if matches!(b.category, Category::Worship | Category::Enhancer) {
                    out.push(Command::Evangelize {
                        apostle: id,
                        belief: b.key.into(),
                    });
                }
            }
        }
        if u.kind == "guru" && u.charges > 0 && u.movement > 0 {
            out.push(Command::Heal { guru: id });
        }
        if u.charges > 0
            && u.movement > 0
            && matches!(u.kind.as_str(), "missionary" | "apostle" | "inquisitor")
        {
            for (city, c) in game
                .cities
                .iter()
                .filter(|(_, c)| p.visible.contains(&c.plot))
            {
                if near(game, u.plot, c.plot, 1) {
                    if u.kind == "inquisitor" {
                        out.push(Command::RemoveHeresy { unit: id, city });
                    } else {
                        out.push(Command::Spread { unit: id, city });
                    }
                }
            }
        }
        if u.attacks_remaining > 0
            && u.movement > 0
            && matches!(u.kind.as_str(), "apostle" | "inquisitor")
        {
            for (defender, v) in game
                .units
                .iter()
                .filter(|(_, v)| p.visible.contains(&v.plot))
            {
                if near(game, u.plot, v.plot, 1) {
                    out.push(Command::TheologicalCombat {
                        attacker: id,
                        defender,
                    });
                }
            }
        }
    }
    for &city in &p.cities {
        for kind in ["missionary", "apostle", "guru", "inquisitor"] {
            out.push(Command::Purchase {
                city,
                kind: kind.into(),
            });
        }
    }
    out.retain(|cmd| validate(rules, game, actor, cmd).is_ok());
    out
}
/// Local follower and pantheon effects; founder income is credited separately each turn.
pub fn city_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    beliefs::city_yields(rules, game, city)
}
pub fn plot_yields(_rules: &Ruleset, game: &Game, owner: PlayerId, plot: PlotId) -> Yields {
    beliefs::plot_yields(_rules, game, owner, plot)
}
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    // Buildings and healing apply to owners regardless of whether they founded a faith.
    let favor = game
        .cities
        .iter()
        .filter(|(id, c)| c.owner == actor && building(game, *id, "pagoda"))
        .count() as i32;
    if let Some(p) = game.players.get_mut(actor) {
        p.diplomatic_favor = p.diplomatic_favor.saturating_add(favor);
    }
    let healing: Vec<_> = game
        .units
        .iter()
        .filter(|(_, u)| u.owner == actor && u.religion.is_some() && u.hp < 100)
        .filter_map(|(id, u)| {
            let heal = game
                .districts
                .iter()
                .filter(|(_, d)| {
                    d.kind == "holy_site"
                        && !d.pillaged
                        && near(game, u.plot, d.plot, 1)
                        && game.cities.get(d.city).is_some_and(|c| c.owner == actor)
                })
                .map(|(_, d)| {
                    let adjacency =
                        crate::query::district_adjacency(rules, game, d.plot, &d.kind).faith;
                    let buildings: i32 = d
                        .buildings
                        .iter()
                        .filter_map(|k| rules.buildings.get(k))
                        .map(|b| b.yields.faith)
                        .sum();
                    ((adjacency + buildings).max(0) * 3 / 100).max(0)
                })
                .max()
                .unwrap_or(0);
            (heal > 0).then_some((id, heal))
        })
        .collect();
    for (id, heal) in healing {
        let u = game.units.get_mut(id).unwrap();
        u.hp = (u.hp + heal).min(100);
    }
    let Some(religion) = game.players.get(actor).and_then(|p| p.religion) else {
        return vec![];
    };
    let followers: u32 = game
        .cities
        .iter()
        .map(|(_, c)| c.religion_followers.get(&religion).copied().unwrap_or(0))
        .sum();
    let cities = game
        .cities
        .iter()
        .filter(|(_, c)| majority(c) == Some(religion))
        .count() as i32;
    let gold = if has(game, religion, "tithe") {
        cities * 300
    } else {
        0
    };
    let science = if has(game, religion, "cross_cultural_dialogue") {
        followers as i32 / 4 * 100
    } else {
        0
    };
    let culture = if has(game, religion, "world_church") {
        followers as i32 / 4 * 100
    } else {
        0
    };
    let pilgrimage = if has(game, religion, "pilgrimage") {
        cities * 200
    } else {
        0
    };
    let mut extra = Yields::ZERO;
    for (cid, c) in game
        .cities
        .iter()
        .filter(|(_, c)| majority(c) == Some(religion))
    {
        for id in &c.districts {
            if let Some(d) = game.districts.get(*id).filter(|d| !d.pillaged) {
                if has(game, religion, "stewardship") {
                    if d.kind == "campus" {
                        extra.science += 200;
                    }
                    if d.kind == "commercial_hub" {
                        extra.gold += 200;
                    }
                }
                if has(game, religion, "lay_ministry") {
                    if d.kind == "theater_square" {
                        extra.culture += 100;
                    }
                    if d.kind == "holy_site" {
                        extra.faith += 100;
                    }
                }
            }
        }
        if has(game, religion, "sacred_places") && game.world.wonders.values().any(|&id| id == cid)
        {
            extra += Yields {
                gold: 200,
                science: 200,
                culture: 200,
                faith: 200,
                ..Yields::ZERO
            };
        }
    }
    let p = game.players.get_mut(actor).unwrap();
    p.gold += extra.gold;
    p.science_progress += extra.science;
    p.culture_progress += extra.culture;
    p.faith += pilgrimage + extra.faith;
    p.gold += gold;
    p.science_progress += science;
    p.culture_progress += culture;
    vec![]
}
pub use beliefs::{
    allows_building_faith_purchase, amenities, border_growth_percent, great_person_bonus, housing,
    population_growth_percent, worship_building_allowed,
};

/// Validate canonical cross references without inventing omitted beliefs or followers.
pub fn validate_state(_rules: &Ruleset, game: &Game) -> Result<(), String> {
    let mut claimed = BTreeSet::new();
    for (_, p) in game.players.iter() {
        if let Some(b) = &p.pantheon
            && !claimed.insert(b.clone())
        {
            return Err("duplicate pantheon".into());
        }
    }
    let mut beliefs_claimed = BTreeSet::new();
    for (_, r) in game.world.religions.iter() {
        if !game.players.contains(r.founder)
            || r.holy_city.is_some_and(|id| !game.cities.contains(id))
        {
            return Err("religion has dangling founder/holy city".into());
        }
        for key in &r.beliefs {
            if !beliefs_claimed.insert(key) {
                return Err("duplicate religion belief".into());
            }
        }
    }
    for (_, c) in game.cities.iter() {
        if c.religion_followers
            .values()
            .map(|&n| u64::from(n))
            .sum::<u64>()
            > u64::from(c.population)
            || c.religious_pressure
                .iter()
                .any(|(id, p)| *p < 0 || !game.world.religions.contains(*id))
        {
            return Err("invalid city religion state".into());
        }
    }
    if game
        .systems
        .religion
        .dar_e_mehr_since
        .keys()
        .any(|id| !game.cities.contains(*id))
    {
        return Err("Dar-e Mehr age references unknown city".into());
    }
    for (_, u) in game.units.iter() {
        if u.religion
            .is_some_and(|id| !game.world.religions.contains(id))
        {
            return Err("unit references unknown religion".into());
        }
    }
    Ok(())
}

/// Notify creation/repair, preserving the canonical era through capture and serialization.
pub fn building_completed(game: &mut Game, city: CityId, key: &str) {
    if key == "dar_e_mehr" {
        game.systems
            .religion
            .dar_e_mehr_since
            .insert(city, game.world.era);
    }
}
pub fn building_repaired(game: &mut Game, city: CityId, key: &str) {
    building_completed(game, city, key);
}
fn strength_bonus(rules: &Ruleset, game: &Game, u: &Unit) -> i32 {
    use crate::modifier::{Context, Effect, Target};
    let Some(p) = game.players.get(u.owner) else {
        return 0;
    };
    let context = Context {
        terrain: game.board.get(u.plot).map(|p| p.terrain),
        technologies: Some(&p.technologies),
        civics: Some(&p.civics),
        unit_class: Some("religious"),
        at_war: game
            .players
            .ids()
            .any(|id| crate::systems::is_at_war(game, u.owner, id)),
        ..Context::default()
    };
    let mut modifiers: Vec<_> = p
        .modifiers
        .iter()
        .chain(crate::civilization::modifiers(rules, p))
        .collect();
    if let Some(gov) = rules.governments.get(&p.government) {
        modifiers.extend(gov.modifiers.iter());
    }
    for policy in &p.policies {
        if let Some(def) = rules.policies.get(policy) {
            modifiers.extend(def.modifiers.iter());
        }
    }
    let modifier_bonus: i32 = modifiers
        .into_iter()
        .filter(|m| m.target == Target::Unit && m.condition.matches(&context))
        .filter_map(|m| {
            if let Effect::ReligiousStrength(n) = m.effect {
                Some(n)
            } else {
                None
            }
        })
        .sum();
    let governor = game
        .cities
        .iter()
        .filter(|(_, c)| c.owner == u.owner && (c.plot == u.plot || c.territory.contains(&u.plot)))
        .map(|(id, _)| crate::diplomacy::religious_strength_bonus(game, id))
        .max()
        .unwrap_or(0);
    modifier_bonus + governor
}
