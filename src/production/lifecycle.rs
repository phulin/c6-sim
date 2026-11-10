use super::*;
use crate::{
    ids::{CityId, DistrictId},
    model::{District, Game},
    rules::Ruleset,
};

pub fn district_completed(district: &District) -> bool {
    district.construction == ConstructionStatus::Complete
}

pub fn district_operational(district: &District) -> bool {
    district_completed(district) && !district.pillaged
}

pub fn continuous(rules: &Ruleset, item: &Production) -> bool {
    matches!(item, Production::Project(key) if rules.projects.get(key).is_some_and(|d| d.process.is_some()))
}

pub fn progress(game: &Game, city: CityId) -> i32 {
    game.cities.get(city).map_or(0, |c| {
        c.production
            .as_ref()
            .map_or(0, |item| c.production_bank.invested(item))
    })
}

pub fn locked_cost(game: &Game, city: CityId, item: &Production) -> Option<i32> {
    game.cities
        .get(city)?
        .production_bank
        .investment(item)?
        .locked_cost
}

/// Physical placement is independent of which target is currently selected.
pub fn placed_district(
    game: &Game,
    city: CityId,
    kind: &str,
    plot: crate::ids::PlotId,
) -> Option<DistrictId> {
    let id = game.board.get(plot)?.district?;
    let district = game.districts.get(id)?;
    (district.city == city && district.kind == kind && !district_completed(district)).then_some(id)
}

/// Validates first, then charges once and creates any physical construction site.
pub fn select(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    item: Production,
) -> Result<(), String> {
    crate::query::can_produce(rules, game, city, &item)?;
    let c = game.cities.get(city).ok_or("unknown production city")?;
    let owner = c.owner;
    let existing = c.production_bank.investment(&item).is_some();
    if !existing {
        let cost = crate::query::production_cost_in_city(rules, game, city, &item)
            .ok_or("production cost unavailable")?;
        if cost < 0 {
            return Err("negative production cost".into());
        }
        let payment = match &item {
            Production::Unit(key) => {
                crate::unit_economy::acquisition_cost(rules, game, Some(city), key)
            }
            _ => None,
        };
        if !crate::unit_economy::can_pay(game, owner, payment.as_ref()) {
            return Err("insufficient strategic stock to start production".into());
        }
        crate::unit_economy::pay_resource(game, owner, payment.as_ref())?;
        let upfront_resources = payment
            .into_iter()
            .map(|p| (p.resource, p.amount))
            .collect();
        if let Production::District { kind, plot } = &item {
            let id = game.districts.insert(District {
                construction: ConstructionStatus::Placed,
                construction_cost: cost,
                city,
                kind: kind.clone(),
                plot: *plot,
                ..District::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(id);
            let preserve_feature = crate::civilization::traits::has(
                rules,
                game.players.get(owner).unwrap(),
                crate::civilization::traits::Trait::NineDragonRiverDelta,
            );
            let tile = game.board.get_mut(*plot).unwrap();
            tile.district = Some(id);
            tile.improvement = None;
            if !preserve_feature {
                tile.feature = None;
            }
            // Resource removal is restricted to bonus resources; the placement
            // validator remains responsible for strategic/luxury restrictions.
            if tile.resource.as_ref().is_some_and(|key| {
                rules
                    .resources
                    .get(key)
                    .is_some_and(|d| d.class == crate::rules::ResourceClass::Bonus)
            }) {
                tile.resource = None;
            }
        }
        game.cities
            .get_mut(city)
            .unwrap()
            .production_bank
            .investments
            .push(ProductionInvestment {
                locked_cost: matches!(item, Production::District { .. }).then_some(cost),
                item: item.clone(),
                invested: 0,
                upfront_resources,
                started_turn: game.turn,
            });
    }
    let c = game.cities.get_mut(city).unwrap();
    if !continuous(rules, &item) {
        c.production_bank.apply_overflow(&item)?;
    }
    c.production = Some(item);
    Ok(())
}

/// Shared entry point for turn production, chops, engineers and project grants.
pub fn add(rules: &Ruleset, game: &mut Game, city: CityId, amount: i32) -> Result<(), String> {
    let c = game.cities.get_mut(city).ok_or("unknown production city")?;
    let selected = c
        .production
        .as_ref()
        .filter(|item| !continuous(rules, item));
    c.production_bank.credit(selected, amount)
}

/// Consume accounting before the engine's single construction callback.
/// Callers preflight requirements and deployment before this mutation.
pub fn finish(game: &mut Game, city: CityId, item: &Production, cost: i32) -> Result<(), String> {
    let c = game.cities.get_mut(city).ok_or("unknown production city")?;
    if c.production.as_ref() != Some(item) {
        return Err("completion target is not selected".into());
    }
    c.production_bank.complete(item, cost)?;
    c.production = None;
    Ok(())
}

/// A grant/purchase of a unique structure supersedes that same city's commitment.
/// Units and repeatable projects represent separate copies and remain invested.
pub fn acquisition_completed(game: &mut Game, city: CityId, item: &Production) {
    if !matches!(item, Production::Unit(_) | Production::Project(_)) {
        if let Some(c) = game.cities.get_mut(city) {
            c.production_bank.remove(item);
            if c.production.as_ref() == Some(item) {
                c.production = None;
            }
        }
    }
    if let Production::Wonder { kind, .. } = item {
        // Public Wiki: losing a wonder race returns half the invested production.
        for (_, c) in game.cities.iter_mut() {
            let lost: Vec<_> = c
                .production_bank
                .investments
                .iter()
                .filter(
                    |entry| matches!(&entry.item, Production::Wonder {kind: k, ..} if k == kind),
                )
                .map(|entry| entry.item.clone())
                .collect();
            for target in lost {
                if let Some(entry) = c.production_bank.remove(&target) {
                    c.production_bank.overflow = c
                        .production_bank
                        .overflow
                        .saturating_add(entry.invested / 2);
                }
                if c.production.as_ref() == Some(&target) {
                    c.production = None;
                }
            }
        }
    }
}

/// Capture retains the city's investments and physical sites, but the new owner
/// must choose what to resume. Payment receipts are historical, never refunded.
pub fn owner_changed(game: &mut Game, city: CityId) {
    if let Some(c) = game.cities.get_mut(city) {
        c.production = None;
    }
}

/// Sabotage affects only the selected commitment, not banked alternatives.
pub fn sabotage(game: &mut Game, city: CityId) {
    if let Some(c) = game.cities.get_mut(city)
        && let Some(item) = c.production.as_ref()
        && let Some(entry) = c
            .production_bank
            .investments
            .iter_mut()
            .find(|entry| &entry.item == item)
    {
        entry.invested = 0;
    }
}

/// Public unit replacement is deterministic rules migration, never a policy
/// selection. Only an unambiguous unlocked direct successor is considered.
/// Distinct previously invested successors are left for the external policy.
pub fn refresh_obsolete(rules: &Ruleset, game: &mut Game, city: CityId) -> Result<bool, String> {
    let c = game.cities.get(city).ok_or("unknown production city")?;
    let Some(Production::Unit(key)) = c.production.as_ref() else {
        return Ok(false);
    };
    let Some(next) = rules.units.get(key).and_then(|d| d.upgrades_to.as_ref()) else {
        return Ok(false);
    };
    let target = Production::Unit(next.clone());
    if c.production_bank.investment(&target).is_some() {
        return Ok(false);
    }
    if crate::query::can_produce(rules, game, city, &target).is_err() {
        return Ok(false);
    }
    let previous = c.production.clone().unwrap();
    let investment = c
        .production_bank
        .investment(&previous)
        .ok_or("selected production has no investment")?;
    let owner = c.owner;
    let mut payment = crate::unit_economy::acquisition_cost(rules, game, Some(city), next);
    if let Some(p) = payment.as_mut() {
        p.amount = (p.amount
            - investment
                .upfront_resources
                .get(&p.resource)
                .copied()
                .unwrap_or(0))
        .max(0);
    }
    if !crate::unit_economy::can_pay(game, owner, payment.as_ref()) {
        return Ok(false);
    }
    crate::unit_economy::pay_resource(game, owner, payment.as_ref())?;
    let c = game.cities.get_mut(city).unwrap();
    let mut investment = c.production_bank.remove(&previous).unwrap();
    investment.item = target.clone();
    if let Some(payment) = payment.filter(|p| p.amount > 0) {
        let paid = investment
            .upfront_resources
            .entry(payment.resource)
            .or_default();
        *paid = paid.saturating_add(payment.amount);
    }
    c.production_bank.investments.push(investment);
    c.production = Some(target);
    Ok(true)
}

pub fn validate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    for (city, c) in game.cities.iter() {
        c.production_bank.validate()?;
        if c.production
            .as_ref()
            .is_some_and(|item| c.production_bank.investment(item).is_none())
        {
            return Err("selected production has no canonical investment".into());
        }
        for entry in &c.production_bank.investments {
            if entry.started_turn > game.turn {
                return Err("production investment starts in the future".into());
            }
            let known = match &entry.item {
                Production::Unit(k) => rules.units.contains_key(k),
                Production::Building(k) => rules.buildings.contains_key(k),
                Production::Wonder { kind, plot } => {
                    rules.wonders.contains_key(kind) && game.board.get(*plot).is_some()
                }
                Production::Project(k) => rules.projects.contains_key(k),
                Production::Repair(target) => game
                    .districts
                    .get(target.district())
                    .is_some_and(|d| d.city == city),
                Production::District { kind, plot } => placed_district(game, city, kind, *plot)
                    .and_then(|id| game.districts.get(id))
                    .is_some_and(|d| entry.locked_cost == Some(d.construction_cost)),
            };
            if !known
                || entry
                    .upfront_resources
                    .keys()
                    .any(|key| !rules.resources.contains_key(key))
            {
                return Err(
                    "production investment references unknown content or construction".into(),
                );
            }
            if continuous(rules, &entry.item) && entry.invested != 0 {
                return Err("continuous process cannot bank completion progress".into());
            }
        }
        for id in &c.districts {
            let Some(d) = game.districts.get(*id) else {
                continue;
            };
            if !district_completed(d) {
                let target = Production::District {
                    kind: d.kind.clone(),
                    plot: d.plot,
                };
                if c.production_bank.investment(&target).is_none()
                    || d.pillaged
                    || !d.buildings.is_empty()
                {
                    return Err("unfinished district has inconsistent production state".into());
                }
            }
        }
    }
    Ok(())
}
