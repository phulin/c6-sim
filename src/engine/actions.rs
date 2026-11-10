use super::*;
use crate::{
    query,
    rules::{Domain, PolicySlot, Requirements, Ruleset},
};
use std::collections::BTreeSet;

pub(super) fn requirements(game: &Game, actor: PlayerId, r: &Requirements) -> bool {
    let p = game.players.get(actor).unwrap();
    r.technology
        .as_ref()
        .is_none_or(|k| p.technologies.contains(k))
        && r.civic.as_ref().is_none_or(|k| p.civics.contains(k))
        && r.resource
            .as_ref()
            .is_none_or(|k| p.resources.get(k).copied().unwrap_or(0) > 0)
}
fn own_unit(game: &Game, actor: PlayerId, id: UnitId) -> Result<&Unit, String> {
    game.units
        .get(id)
        .filter(|u| u.owner == actor)
        .ok_or("unit is not owned".into())
}
fn own_city(game: &Game, actor: PlayerId, id: CityId) -> Result<&City, String> {
    game.cities
        .get(id)
        .filter(|c| c.owner == actor)
        .ok_or("city is not owned".into())
}
fn require(ok: bool, message: &str) -> Result<(), String> {
    if ok { Ok(()) } else { Err(message.into()) }
}
fn builder<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    id: UnitId,
) -> Result<&'a Unit, String> {
    let u = own_unit(game, actor, id)?;
    require(
        rules.units.get(&u.kind).is_some_and(|d| d.can_improve) && u.charges > 0 && u.movement > 0,
        "builder needs a charge and movement",
    )?;
    require(
        game.board.get(u.plot).is_some_and(|p| {
            p.owner == Some(actor) && p.city.is_none() && p.district.is_none() && p.wonder.is_none()
        }),
        "builder must stand on an owned undeveloped plot",
    )?;
    Ok(u)
}
fn target_data(game: &Game, target: &AttackTarget) -> Result<(PlayerId, PlotId, i32), String> {
    match target {
        AttackTarget::Unit(id) => game.units.get(*id).map(|u| (u.owner, u.plot, u.hp)),
        AttackTarget::City(id) => game.cities.get(*id).map(|c| (c.owner, c.plot, c.hp)),
    }
    .ok_or("target does not exist".into())
}
pub(super) fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    let p = game.players.get(actor).ok_or("player does not exist")?;
    match cmd {
        Command::MoveUnit { unit, to } => {
            let u = own_unit(game, actor, *unit)?;
            require(u.movement > 0, "unit has no movement")?;
            require(
                game.board.neighbors(u.plot).contains(to),
                "move must be adjacent",
            )?;
            query::movement_cost(rules, game, *unit, *to).map(|_| ())
        }
        Command::Attack { attacker, target } => {
            let u = own_unit(game, actor, *attacker)?;
            let d = rules.units.get(&u.kind).ok_or("unknown attacker kind")?;
            let (owner, plot, _) = target_data(game, target)?;
            require(
                owner != actor && query::at_war(game, actor, owner),
                "target must be at war",
            )?;
            require(p.visible.contains(&plot), "target is not visible")?;
            require(
                u.movement > 0 && u.attacks_remaining > 0,
                "unit cannot attack",
            )?;
            let ranged = d.ranged.max(d.bombard) > 0;
            require(d.melee > 0 || ranged, "civilian cannot attack")?;
            require(
                game.board
                    .distance(u.plot, plot)
                    .is_some_and(|n| n <= if ranged { d.range } else { 1 }),
                "target out of range",
            )?;
            if matches!(target, AttackTarget::City(_)) && ranged {
                require(
                    target_data(game, target)?.2 > 1,
                    "ranged attacks cannot capture cities",
                )?;
            }
            Ok(())
        }
        Command::FoundCity { settler, name } => {
            let u = own_unit(game, actor, *settler)?;
            require(
                rules.units.get(&u.kind).is_some_and(|d| d.can_found) && u.movement > 0,
                "unit cannot found a city",
            )?;
            let plot = game.board.get(u.plot).ok_or("invalid plot")?;
            require(
                !matches!(
                    plot.terrain,
                    Terrain::Mountain | Terrain::Ocean | Terrain::Coast
                ) && plot.city.is_none()
                    && plot.district.is_none()
                    && plot.wonder.is_none()
                    && plot.owner.is_none_or(|o| o == actor),
                "invalid city location",
            )?;
            require(
                game.cities
                    .iter()
                    .all(|(_, c)| game.board.distance(c.plot, u.plot).unwrap_or(0) >= 4),
                "cities must be four hexes apart",
            )?;
            require(
                !name.trim().is_empty() && name.len() <= 128,
                "city name required (max 128 bytes)",
            )
        }
        Command::SkipUnit { unit } | Command::FortifyUnit { unit } => {
            let u = own_unit(game, actor, *unit)?;
            require(u.movement > 0, "unit has no movement")
        }
        Command::PromoteUnit { unit } => {
            let u = own_unit(game, actor, *unit)?;
            require(
                u.movement > 0 && u.experience >= 15 * (u.promotions.len() as u32 + 1),
                "promotion not earned",
            )
        }
        Command::UpgradeUnit { unit } => {
            let u = own_unit(game, actor, *unit)?;
            let d = rules.units.get(&u.kind).ok_or("unknown unit")?;
            let next = rules
                .units
                .get(d.upgrades_to.as_ref().ok_or("no upgrade")?)
                .ok_or("unknown upgrade")?;
            require(
                u.movement > 0
                    && game
                        .board
                        .get(u.plot)
                        .is_some_and(|t| t.owner == Some(actor)),
                "upgrade requires movement and friendly territory",
            )?;
            require(
                requirements(game, actor, &next.requirements)
                    && p.gold >= upgrade_cost(d.cost, next.cost),
                "upgrade requirements or gold missing",
            )
        }
        Command::ImproveTile {
            builder: id,
            improvement,
        } => {
            let u = builder(rules, game, actor, *id)?;
            let tile = game.board.get(u.plot).unwrap();
            let d = rules
                .improvements
                .get(improvement)
                .ok_or("unknown improvement")?;
            require(
                requirements(game, actor, &d.requirements),
                "improvement prerequisites missing",
            )?;
            require(tile.improvement.is_none(), "plot already improved")?;
            require(
                improvement != "lumber_mill" || tile.feature == Some(Feature::Woods),
                "lumber mill requires woods",
            )?;
            require(
                !d.requires_hills
                    || tile.hills
                    || tile
                        .resource
                        .as_ref()
                        .is_some_and(|r| d.valid_resources.contains(r)),
                "improvement requires hills",
            )?;
            require(
                d.valid_terrains.is_empty() || d.valid_terrains.contains(&tile.terrain),
                "invalid improvement terrain",
            )?;
            require(
                d.valid_resources.is_empty()
                    || matches!(improvement.as_str(), "farm" | "mine")
                    || tile
                        .resource
                        .as_ref()
                        .is_some_and(|r| d.valid_resources.contains(r)),
                "improvement requires matching resource",
            )
        }
        Command::RepairTile { builder: id } => {
            let u = builder(rules, game, actor, *id)?;
            let tile = game.board.get(u.plot).unwrap();
            require(
                tile.pillaged || tile.improvement.as_ref().is_some_and(|i| i.pillaged),
                "nothing to repair",
            )
        }
        Command::RemoveFeature { builder: id } => {
            let u = builder(rules, game, actor, *id)?;
            require(
                matches!(
                    game.board.get(u.plot).unwrap().feature,
                    Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
                ),
                "feature cannot be removed",
            )
        }
        Command::SetProduction { city, production } => {
            let c = own_city(game, actor, *city)?;
            require(
                c.production.as_ref() != Some(production),
                "production already selected",
            )?;
            query::can_produce(rules, game, *city, production)
        }
        Command::Purchase {
            city,
            item,
            currency,
        } => {
            own_city(game, actor, *city)?;
            query::can_produce(rules, game, *city, item)?;
            if let Production::Unit(k) = item {
                require(
                    production_spawn_plot(rules, game, *city, k).is_some(),
                    "no room for purchased unit",
                )?;
            }
            let cost = purchase_cost(rules, item, *currency)
                .ok_or("item cannot be purchased with this currency")?;
            require(
                match currency {
                    Currency::Gold => p.gold,
                    Currency::Faith => p.faith,
                } >= cost,
                "insufficient currency",
            )
        }
        Command::ChooseResearch { technology } => {
            let d = rules
                .technologies
                .get(technology)
                .ok_or("unknown technology")?;
            require(
                !p.technologies.contains(technology)
                    && p.researching.as_ref() != Some(technology)
                    && d.prerequisites.iter().all(|k| p.technologies.contains(k)),
                "technology unavailable",
            )
        }
        Command::ChooseCivic { civic } => {
            let d = rules.civics.get(civic).ok_or("unknown civic")?;
            require(
                !p.civics.contains(civic)
                    && p.civic.as_ref() != Some(civic)
                    && d.prerequisites.iter().all(|k| p.civics.contains(k)),
                "civic unavailable",
            )
        }
        Command::AssignCitizen { city, plot, worked } => {
            let c = own_city(game, actor, *city)?;
            require(
                query::workable_plots(game, *city).contains(plot) && *plot != c.plot,
                "plot cannot be worked",
            )?;
            require(
                c.worked_plots.contains(plot) != *worked,
                "assignment unchanged",
            )?;
            require(
                !*worked || c.worked_plots.len() < (c.population as usize),
                "all citizens assigned",
            )
        }
        Command::SetCitizenFocus { city, focus } => {
            let c = own_city(game, actor, *city)?;
            require(c.focus != *focus, "focus unchanged")
        }
        Command::SetGovernment { government } => {
            let d = rules
                .governments
                .get(government)
                .ok_or("unknown government")?;
            require(
                p.government != *government && requirements(game, actor, &d.requirements),
                "government unavailable",
            )
        }
        Command::SetPolicies { policies } => {
            let unique: BTreeSet<_> = policies.iter().collect();
            require(unique.len() == policies.len(), "duplicate policy")?;
            require(
                p.policies != policies.iter().cloned().collect(),
                "policies unchanged",
            )?;
            let gov = rules
                .governments
                .get(&p.government)
                .ok_or("unknown government")?;
            let mut slots = [gov.military_slots, gov.economic_slots, gov.diplomatic_slots];
            let mut wild = gov.wildcard_slots;
            for key in policies {
                let d = rules.policies.get(key).ok_or("unknown policy")?;
                require(
                    requirements(game, actor, &d.requirements),
                    "policy unavailable",
                )?;
                let i = match d.slot {
                    PolicySlot::Military => Some(0),
                    PolicySlot::Economic => Some(1),
                    PolicySlot::Diplomatic => Some(2),
                    PolicySlot::Wildcard => None,
                };
                if let Some(i) = i.filter(|i| slots[*i] > 0) {
                    slots[i] -= 1;
                } else {
                    require(wild > 0, "government has no matching policy slot")?;
                    wild -= 1;
                }
            }
            Ok(())
        }
        Command::System(cmd) => crate::systems::validate(rules, game, actor, cmd),
        Command::EndTurn => require(
            obligations(rules, game, actor).is_empty(),
            "mandatory decisions remain",
        ),
    }
}
fn upgrade_cost(old: i32, new: i32) -> i32 {
    (new - old).max(0) * 2 + 1000
}
fn purchase_cost(rules: &Ruleset, item: &Production, currency: Currency) -> Option<i32> {
    match (item, currency) {
        (Production::Unit(k), Currency::Gold) => rules
            .units
            .get(k)
            .and_then(|d| (d.gold_cost > 0).then_some(d.gold_cost)),
        (Production::Unit(k), Currency::Faith) => rules
            .units
            .get(k)
            .and_then(|d| (d.faith_cost > 0).then_some(d.faith_cost)),
        (Production::Building(k), Currency::Gold) => rules
            .buildings
            .get(k)
            .and_then(|d| (d.gold_cost > 0).then_some(d.gold_cost)),
        _ => None,
    }
}
pub(super) fn obligations(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Obligation> {
    if game.phase == Phase::Finished {
        return vec![];
    }
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    let mut out = Vec::new();
    if p.kind != PlayerKind::Major {
        return out;
    }
    if p.researching.is_none()
        && rules.technologies.iter().any(|(k, d)| {
            !p.technologies.contains(k)
                && d.prerequisites.iter().all(|x| p.technologies.contains(x))
        })
    {
        out.push(Obligation::Research);
    }
    if p.civic.is_none()
        && rules.civics.iter().any(|(k, d)| {
            !p.civics.contains(k) && d.prerequisites.iter().all(|x| p.civics.contains(x))
        })
    {
        out.push(Obligation::Civic);
    }
    for id in &p.cities {
        if game.cities.get(*id).is_some_and(|c| c.production.is_none()) {
            out.push(Obligation::Production(*id));
        }
    }
    out
}
pub(super) fn apply(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    cmd: Command,
) -> Vec<String> {
    let mut events = Vec::new();
    match cmd {
        Command::MoveUnit { unit, to } => {
            let cost = query::movement_cost(rules, game, unit, to).unwrap();
            let water = matches!(
                game.board.get(to).unwrap().terrain,
                Terrain::Ocean | Terrain::Coast
            );
            let u = game.units.get_mut(unit).unwrap();
            u.plot = to;
            u.movement = (u.movement - cost).max(0);
            u.fortified = false;
            u.asleep = false;
            u.embarked = water && rules.units[&u.kind].domain == Domain::Land;
            events.push(format!("Unit {} moved to {}", unit.0, to.0));
        }
        Command::Attack { attacker, target } => combat(rules, game, attacker, target, &mut events),
        Command::FoundCity { settler, name } => {
            let plot = game.units.get(settler).unwrap().plot;
            let capital = game.players.get(actor).unwrap().capital.is_none();
            let mut territory: BTreeSet<_> = game
                .board
                .neighbors(plot)
                .into_iter()
                .filter(|p| game.board.get(*p).unwrap().owner.is_none_or(|o| o == actor))
                .collect();
            territory.insert(plot);
            let city = game.cities.insert(City {
                owner: actor,
                founder: actor,
                name: name.clone(),
                plot,
                population: 1,
                hp: 200,
                loyalty: 100,
                capital,
                territory: territory.clone(),
                founded_turn: game.turn,
                ..City::default()
            });
            let district = game.districts.insert(District {
                city,
                kind: "city_center".into(),
                plot,
                ..District::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(district);
            for p in territory {
                game.board.get_mut(p).unwrap().owner = Some(actor);
            }
            let tile = game.board.get_mut(plot).unwrap();
            tile.city = Some(city);
            tile.district = Some(district);
            tile.improvement = None;
            tile.feature = None;
            let p = game.players.get_mut(actor).unwrap();
            p.cities.push(city);
            if capital {
                p.capital = Some(city);
            }
            remove_unit(game, settler);
            assign_citizens(rules, game, city);
            events.push(format!("Founded {name}"));
        }
        Command::SkipUnit { unit } => {
            game.units.get_mut(unit).unwrap().movement = 0;
        }
        Command::FortifyUnit { unit } => {
            let u = game.units.get_mut(unit).unwrap();
            u.fortified = true;
            u.movement = 0;
        }
        Command::PromoteUnit { unit } => {
            let u = game.units.get_mut(unit).unwrap();
            u.promotions
                .insert(format!("veteran_{}", u.promotions.len() + 1));
            u.hp = (u.hp + 50).min(100);
            u.movement = 0;
            events.push(format!("Unit {} promoted", unit.0));
        }
        Command::UpgradeUnit { unit } => {
            let old = rules.units[&game.units.get(unit).unwrap().kind].clone();
            let key = old.upgrades_to.unwrap();
            let d = &rules.units[&key];
            game.players.get_mut(actor).unwrap().gold -= upgrade_cost(old.cost, d.cost);
            let u = game.units.get_mut(unit).unwrap();
            u.kind = key;
            u.movement = 0;
            u.attacks_remaining = 0;
            events.push(format!("Unit {} upgraded", unit.0));
        }
        Command::ImproveTile {
            builder,
            improvement,
        } => {
            let plot = game.units.get(builder).unwrap().plot;
            game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                kind: improvement.clone(),
                pillaged: false,
            });
            consume_charge(game, builder);
            events.push(format!("Built {improvement}"));
        }
        Command::RepairTile { builder } => {
            let plot = game.units.get(builder).unwrap().plot;
            let t = game.board.get_mut(plot).unwrap();
            t.pillaged = false;
            if let Some(i) = &mut t.improvement {
                i.pillaged = false;
            }
            game.units.get_mut(builder).unwrap().movement = 0;
            events.push("Repaired plot".into());
        }
        Command::RemoveFeature { builder } => {
            let plot = game.units.get(builder).unwrap().plot;
            game.board.get_mut(plot).unwrap().feature = None;
            let city = game
                .cities
                .iter()
                .find(|(_, c)| c.owner == actor && c.territory.contains(&plot))
                .map(|(id, _)| id);
            if let Some(id) = city {
                game.cities.get_mut(id).unwrap().production_progress += 2000;
            }
            consume_charge(game, builder);
            events.push("Removed feature".into());
        }
        Command::SetProduction { city, production } => {
            let c = game.cities.get_mut(city).unwrap();
            c.production = Some(production);
            c.production_progress = 0;
        }
        Command::Purchase {
            city,
            item,
            currency,
        } => {
            let cost = purchase_cost(rules, &item, currency).unwrap();
            let p = game.players.get_mut(actor).unwrap();
            match currency {
                Currency::Gold => p.gold -= cost,
                Currency::Faith => p.faith -= cost,
            };
            complete_production(rules, game, city, item, &mut events);
        }
        Command::ChooseResearch { technology } => {
            game.players.get_mut(actor).unwrap().researching = Some(technology)
        }
        Command::ChooseCivic { civic } => game.players.get_mut(actor).unwrap().civic = Some(civic),
        Command::AssignCitizen { city, plot, worked } => {
            let c = game.cities.get_mut(city).unwrap();
            if worked {
                c.worked_plots.insert(plot);
            } else {
                c.worked_plots.remove(&plot);
            }
        }
        Command::SetCitizenFocus { city, focus } => {
            game.cities.get_mut(city).unwrap().focus = focus;
            assign_citizens(rules, game, city);
        }
        Command::SetGovernment { government } => {
            let p = game.players.get_mut(actor).unwrap();
            p.government = government;
            p.policies.clear();
        }
        Command::SetPolicies { policies } => {
            game.players.get_mut(actor).unwrap().policies = policies.into_iter().collect()
        }
        Command::System(command) => {
            events.extend(crate::systems::apply(rules, game, actor, command))
        }
        Command::EndTurn => super::turn::end_turn(rules, game, actor, &mut events),
    }
    events
}
fn consume_charge(game: &mut Game, id: UnitId) {
    let u = game.units.get_mut(id).unwrap();
    u.charges -= 1;
    u.movement = 0;
    if u.charges == 0 {
        remove_unit(game, id);
    }
}
pub(super) fn remove_unit(game: &mut Game, id: UnitId) {
    if let Some(u) = game.units.remove(id)
        && let Some(p) = game.players.get_mut(u.owner)
    {
        p.units.retain(|x| *x != id);
    }
}
pub(super) fn spawn_unit(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    plot: PlotId,
) -> UnitId {
    let d = &rules.units[key];
    let id = game.units.insert(Unit {
        owner: actor,
        kind: key.into(),
        plot,
        hp: 100,
        movement: d.movement,
        attacks_remaining: 1,
        charges: d.charges,
        ..Unit::default()
    });
    game.players.get_mut(actor).unwrap().units.push(id);
    id
}
fn combat(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    target: AttackTarget,
    events: &mut Vec<String>,
) {
    let attacker = game.units.get(id).unwrap().clone();
    let def = query::unit_stats(rules, game, id).unwrap();
    let ranged = def.ranged.max(def.bombard) > 0;
    let attack = if ranged {
        def.ranged.max(def.bombard)
    } else {
        def.melee
    } + attacker.promotions.len() as i32 * 3;
    let (owner, plot, _) = target_data(game, &target).unwrap();
    let defense = match &target {
        AttackTarget::Unit(t) => {
            let u = game.units.get(*t).unwrap();
            query::unit_stats(rules, game, *t).unwrap().melee
                + u.promotions.len() as i32 * 3
                + if u.fortified { 6 } else { 0 }
        }
        AttackTarget::City(c) => {
            let c = game.cities.get(*c).unwrap();
            20 + c.population as i32 * 2 + if c.walls > 0 { 10 } else { 0 }
        }
    };
    // Approximate Civ-style exponential damage; one independent gameplay draw per damage roll.
    let roll = game.rng.gameplay.below(11).unwrap() as i32 - 5;
    let damage = ((30.0 * ((attack - defense) as f64 * 0.04).exp()) as i32 + roll).clamp(1, 100);
    let retaliation = if ranged {
        0
    } else {
        let roll = game.rng.gameplay.below(11).unwrap() as i32 - 5;
        ((30.0 * ((defense - attack) as f64 * 0.04).exp()) as i32 + roll).clamp(1, 100)
    };
    let u = game.units.get_mut(id).unwrap();
    u.hp -= retaliation;
    u.movement = 0;
    u.attacks_remaining -= 1;
    u.fortified = false;
    u.experience += if ranged { 2 } else { 5 };
    let mut won = false;
    match target {
        AttackTarget::Unit(t) => {
            let u = game.units.get_mut(t).unwrap();
            u.hp -= damage;
            u.experience += 3;
            if u.hp <= 0 {
                remove_unit(game, t);
                won = true;
            }
        }
        AttackTarget::City(c) => {
            let city = game.cities.get_mut(c).unwrap();
            let absorbed = damage.min(city.walls);
            city.walls -= absorbed;
            city.hp = (city.hp - (damage - absorbed)).max(if ranged { 1 } else { 0 });
            if city.hp == 0 && game.units.get(id).unwrap().hp > 0 {
                let city = game.cities.get_mut(c).unwrap();
                city.owner = attacker.owner;
                city.hp = 100;
                city.population = city.population.saturating_sub(1).max(1);
                city.occupied = true;
                city.governor = None;
                city.production = None;
                city.production_progress = 0;
                let territory = city.territory.clone();
                game.players
                    .get_mut(owner)
                    .unwrap()
                    .cities
                    .retain(|x| *x != c);
                let defender = game.players.get_mut(owner).unwrap();
                if defender.capital == Some(c) {
                    defender.capital = defender.cities.first().copied();
                }
                let victor = game.players.get_mut(attacker.owner).unwrap();
                victor.cities.push(c);
                if victor.capital.is_none() {
                    victor.capital = Some(c);
                }
                for t in territory {
                    game.board.get_mut(t).unwrap().owner = Some(attacker.owner);
                }
                let routes: Vec<_> = game
                    .trade_routes
                    .iter()
                    .filter(|(_, r)| r.origin == c)
                    .map(|(id, _)| id)
                    .collect();
                for id in routes {
                    game.trade_routes.remove(id);
                }
                for governor in &mut game.players.get_mut(owner).unwrap().governors {
                    if governor.city == Some(c) {
                        governor.city = None;
                    }
                }
                game.systems.governor_established.remove(&c);
                assign_citizens(rules, game, c);
                normalize_followers(game, c);
                won = true;
                events.push(format!("Captured city {}", c.0));
            }
        }
    }
    if game.units.get(id).unwrap().hp <= 0 {
        remove_unit(game, id);
    } else if won && !ranged {
        game.units.get_mut(id).unwrap().plot = plot;
    }
    // Capturing the final city eliminates the defender and removes its remaining armies.
    if game
        .players
        .get(owner)
        .is_some_and(|p| p.kind == PlayerKind::Major && p.cities.is_empty())
        && matches!(target, AttackTarget::City(_))
    {
        let units = game.players.get(owner).unwrap().units.clone();
        for u in units {
            remove_unit(game, u);
        }
        game.players.get_mut(owner).unwrap().alive = false;
    }
    events.push(format!("Attack dealt {damage}; retaliation {retaliation}"));
}
pub(super) fn assign_citizens(rules: &Ruleset, game: &mut Game, city: CityId) {
    let c = game.cities.get(city).unwrap();
    let focus = c.focus;
    let pop = c.population as usize;
    let center = c.plot;
    let mut plots: Vec<_> = query::workable_plots(game, city)
        .into_iter()
        .filter(|p| *p != center)
        .map(|p| {
            let y = query::tile_yields(rules, game, p);
            let score = match focus {
                CitizenFocus::Balanced => {
                    y.food * 3 + y.production * 3 + y.gold + y.science * 2 + y.culture * 2 + y.faith
                }
                CitizenFocus::Food => y.food * 10 + y.production,
                CitizenFocus::Production => y.production * 10 + y.food,
                CitizenFocus::Gold => y.gold * 10 + y.food,
                CitizenFocus::Science => y.science * 10 + y.food,
                CitizenFocus::Culture => y.culture * 10 + y.food,
                CitizenFocus::Faith => y.faith * 10 + y.food,
            };
            (p, score)
        })
        .collect();
    plots.sort_by_key(|(p, s)| (std::cmp::Reverse(*s), *p));
    game.cities.get_mut(city).unwrap().worked_plots =
        plots.into_iter().take(pop).map(|(p, _)| p).collect();
}
pub(super) fn complete_production(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    item: Production,
    events: &mut Vec<String>,
) {
    let c = game.cities.get(city).unwrap();
    let actor = c.owner;
    match item {
        Production::Unit(k) => {
            if rules.units[&k].can_found {
                game.cities.get_mut(city).unwrap().population = game
                    .cities
                    .get(city)
                    .unwrap()
                    .population
                    .saturating_sub(1)
                    .max(1);
                assign_citizens(rules, game, city);
            }
            let spawn =
                production_spawn_plot(rules, game, city, &k).expect("production spawn preflight");
            spawn_unit(rules, game, actor, &k, spawn);
            events.push(format!("City {} completed {k}", city.0));
        }
        Production::Building(k) => {
            let d = &rules.buildings[&k];
            let district = game
                .cities
                .get(city)
                .unwrap()
                .districts
                .iter()
                .copied()
                .find(|id| {
                    game.districts
                        .get(*id)
                        .is_some_and(|d2| d2.kind == d.district)
                })
                .unwrap();
            game.districts
                .get_mut(district)
                .unwrap()
                .buildings
                .insert(k.clone());
            game.cities.get_mut(city).unwrap().walls += d.defense;
            events.push(format!("City {} completed {k}", city.0));
        }
        Production::District { kind, plot } => {
            let id = game.districts.insert(District {
                city,
                kind: kind.clone(),
                plot,
                ..District::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(id);
            let p = game.board.get_mut(plot).unwrap();
            p.district = Some(id);
            p.feature = None;
            p.improvement = None;
            events.push(format!("Completed {kind}"));
        }
        Production::Wonder { kind, plot } => {
            game.world.wonders.insert(kind.clone(), city);
            let tile = game.board.get_mut(plot).unwrap();
            tile.wonder = Some(kind.clone());
            tile.improvement = None;
            tile.feature = None;
            events.push(format!("Completed wonder {kind}"));
        }
        Production::Project(k) => {
            *game
                .cities
                .get_mut(city)
                .unwrap()
                .completed_projects
                .entry(k.clone())
                .or_default() += 1;
            let d = &rules.projects[&k];
            let p = game.players.get_mut(actor).unwrap();
            p.gold += d.completion_yields.gold;
            p.faith += d.completion_yields.faith;
            p.science_progress += d.completion_yields.science;
            p.culture_progress += d.completion_yields.culture;
            if let Some(class) = &d.great_person_class {
                *p.great_people_points.entry(class.clone()).or_default() += d.great_person_points;
            }
            let c = game.cities.get_mut(city).unwrap();
            c.food += d.completion_yields.food;
            c.production_progress += d.completion_yields.production;
            events.extend(crate::systems::project_completed(
                rules, game, actor, city, &k,
            ));
            events.push(format!("Completed project {k}"));
        }
    }
}
pub(super) fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    if game.phase == Phase::Finished {
        return vec![];
    }
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    let mut candidates = Vec::new();
    for unit in &p.units {
        let Some(u) = game.units.get(*unit) else {
            continue;
        };
        for to in game.board.neighbors(u.plot) {
            candidates.push(Command::MoveUnit { unit: *unit, to });
        }
        let range = rules.units.get(&u.kind).map_or(1, |d| {
            if d.ranged.max(d.bombard) > 0 {
                d.range
            } else {
                1
            }
        });
        for (id, t) in game.units.iter() {
            if t.owner != actor
                && query::at_war(game, actor, t.owner)
                && p.visible.contains(&t.plot)
                && game
                    .board
                    .distance(u.plot, t.plot)
                    .is_some_and(|d| d <= range)
            {
                candidates.push(Command::Attack {
                    attacker: *unit,
                    target: AttackTarget::Unit(id),
                });
            }
        }
        for (id, c) in game.cities.iter() {
            if c.owner != actor
                && query::at_war(game, actor, c.owner)
                && p.visible.contains(&c.plot)
                && game
                    .board
                    .distance(u.plot, c.plot)
                    .is_some_and(|d| d <= range)
            {
                candidates.push(Command::Attack {
                    attacker: *unit,
                    target: AttackTarget::City(id),
                });
            }
        }
        candidates.extend([
            Command::FoundCity {
                settler: *unit,
                name: format!("{} {}", p.name, p.cities.len() + 1),
            },
            Command::SkipUnit { unit: *unit },
            Command::FortifyUnit { unit: *unit },
            Command::PromoteUnit { unit: *unit },
            Command::UpgradeUnit { unit: *unit },
            Command::RepairTile { builder: *unit },
            Command::RemoveFeature { builder: *unit },
        ]);
        for improvement in rules.improvements.keys() {
            candidates.push(Command::ImproveTile {
                builder: *unit,
                improvement: improvement.clone(),
            });
        }
    }
    for city in &p.cities {
        let Some(c) = game.cities.get(*city) else {
            continue;
        };
        let mut production: Vec<_> = rules
            .units
            .keys()
            .cloned()
            .map(Production::Unit)
            .chain(rules.buildings.keys().cloned().map(Production::Building))
            .chain(rules.projects.keys().cloned().map(Production::Project))
            .collect();
        for plot in &c.territory {
            for kind in rules.districts.keys() {
                production.push(Production::District {
                    kind: kind.clone(),
                    plot: *plot,
                });
            }
            for kind in rules.wonders.keys() {
                production.push(Production::Wonder {
                    kind: kind.clone(),
                    plot: *plot,
                });
            }
        }
        for item in production {
            candidates.push(Command::SetProduction {
                city: *city,
                production: item.clone(),
            });
            for currency in [Currency::Gold, Currency::Faith] {
                candidates.push(Command::Purchase {
                    city: *city,
                    item: item.clone(),
                    currency,
                });
            }
        }
        for focus in [
            CitizenFocus::Balanced,
            CitizenFocus::Food,
            CitizenFocus::Production,
            CitizenFocus::Gold,
            CitizenFocus::Science,
            CitizenFocus::Culture,
            CitizenFocus::Faith,
        ] {
            candidates.push(Command::SetCitizenFocus { city: *city, focus });
        }
    }
    for technology in rules.technologies.keys() {
        candidates.push(Command::ChooseResearch {
            technology: technology.clone(),
        });
    }
    for civic in rules.civics.keys() {
        candidates.push(Command::ChooseCivic {
            civic: civic.clone(),
        });
    }
    for government in rules.governments.keys() {
        candidates.push(Command::SetGovernment {
            government: government.clone(),
        });
    }
    for key in rules.policies.keys() {
        let mut policies = p.policies.iter().cloned().collect::<Vec<_>>();
        if let Some(i) = policies.iter().position(|k| k == key) {
            policies.remove(i);
        } else {
            policies.push(key.clone());
        }
        candidates.push(Command::SetPolicies { policies });
    }
    candidates.extend(
        crate::systems::legal_commands(rules, game, actor)
            .into_iter()
            .map(Command::System),
    );
    candidates.push(Command::EndTurn);
    candidates
        .into_iter()
        .filter(|cmd| validate(rules, game, actor, cmd).is_ok())
        .collect()
}

pub(super) fn normalize_followers(game: &mut Game, city: CityId) {
    let c = game.cities.get_mut(city).unwrap();
    let mut remaining = c.population;
    for count in c.religion_followers.values_mut() {
        *count = (*count).min(remaining);
        remaining -= *count;
    }
}

pub(super) fn production_spawn_plot(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: &str,
) -> Option<PlotId> {
    let c = game.cities.get(city)?;
    let d = rules.units.get(key)?;
    let civilian = matches!(
        d.class,
        crate::rules::UnitClass::Civilian
            | crate::rules::UnitClass::Religious
            | crate::rules::UnitClass::Support
    );
    std::iter::once(c.plot)
        .chain(game.board.neighbors(c.plot))
        .find(|plot| {
            let t = game.board.get(*plot).unwrap();
            let domain_ok = match d.domain {
                Domain::Land => !matches!(
                    t.terrain,
                    Terrain::Coast | Terrain::Ocean | Terrain::Mountain
                ),
                Domain::Sea => {
                    matches!(t.terrain, Terrain::Coast | Terrain::Ocean) || t.city.is_some()
                }
                Domain::Air => t.city.is_some(),
            };
            domain_ok
                && t.owner.is_none_or(|owner| owner == c.owner)
                && !game.units.iter().any(|(_, u)| {
                    u.plot == *plot
                        && (u.owner != c.owner
                            || rules.units.get(&u.kind).is_some_and(|other| {
                                matches!(
                                    other.class,
                                    crate::rules::UnitClass::Civilian
                                        | crate::rules::UnitClass::Religious
                                        | crate::rules::UnitClass::Support
                                ) == civilian
                            }))
                })
        })
}
