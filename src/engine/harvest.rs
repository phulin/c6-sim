//! Resource harvesting uses installed definitions and borrowed actor-known site facts.
use super::*;
use crate::{
    civilization,
    model::{City, Player, Plot, Unit},
    rules::{HarvestYield, ResourceAcquisition, ResourceClass, ResourceHarvest},
    visibility::Observation,
};

pub(super) struct Plan<'r> {
    builder: UnitId,
    city: CityId,
    plot: PlotId,
    resource: &'r str,
    credit: Credit,
}

pub(super) struct Credit {
    kind: HarvestYield,
    amount: i32,
    production_percent: i64,
}

impl Credit {
    pub(super) fn quote(
        rules: &Ruleset,
        game: &Game,
        city: CityId,
        kind: HarvestYield,
        amount: i32,
    ) -> Self {
        let production_percent = if kind == HarvestYield::Production {
            crate::query::production_percent(rules, game, city)
        } else {
            0
        };
        Self {
            kind,
            amount,
            production_percent,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Site<'a> {
    actor: PlayerId,
    player: &'a Player,
    unit: &'a Unit,
    tile: &'a Plot,
    restricted: bool,
}

/// Both adapters provide borrowed facts for the same local eligibility predicate.
fn assess<'r>(
    rules: &'r Ruleset,
    site: Site<'_>,
    city_eligible: impl FnOnce() -> bool,
) -> Result<(&'r str, &'r ResourceHarvest), &'static str> {
    let Site {
        actor,
        player,
        unit,
        tile,
        restricted,
    } = site;
    assess_work(actor, unit, tile, restricted, false)?;
    if !rules
        .units
        .get(unit.kind.as_str())
        .is_some_and(|d| d.can_harvest_resources)
        || unit.charges == 0
    {
        return Err("harvesting needs an owned capable worker with a charge and movement");
    }
    if !civilization::complete::can_harvest_resource(rules, player) {
        return Err("civilization cannot harvest resources");
    }
    if tile.improvement.is_some() || !city_eligible() {
        return Err("harvesting needs an unimproved plot in the beneficiary city's territory");
    }
    let (key, resource) = tile
        .resource
        .as_deref()
        .and_then(|key| rules.resources.get_key_value(key))
        .ok_or("no known harvestable resource")?;
    let harvest = resource
        .harvest
        .as_ref()
        .filter(|_| {
            resource.class == ResourceClass::Bonus
                && resource.acquisition == ResourceAcquisition::Map
        })
        .ok_or("resource harvesting is unsupported for this definition")?;
    if !player.technologies.contains(&harvest.technology) {
        return Err("resource harvest technology missing");
    }
    Ok((key.as_str(), harvest))
}

fn beneficiary(actor: PlayerId, plot: PlotId, city: &City) -> bool {
    city.owner == actor && city.territory.contains(&plot)
}

/// Shared local work eligibility, independent of charges and resource type.
fn assess_work(
    actor: PlayerId,
    unit: &Unit,
    tile: &Plot,
    restricted: bool,
    neutral_infrastructure: bool,
) -> Result<(), &'static str> {
    if unit.owner != actor || unit.movement.is_empty() {
        return Err("work needs an owned unit with movement");
    }
    if restricted
        || (tile.owner != Some(actor) && !neutral_infrastructure)
        || tile.city.is_some()
        || tile.district.is_some()
        || tile.wonder.is_some()
    {
        return Err("work needs an owned plot without city, district, wonder or work restriction");
    }
    Ok(())
}

fn assess_removal(
    rules: &Ruleset,
    actor: PlayerId,
    unit: &Unit,
    tile: &Plot,
    restricted: bool,
) -> Result<(), &'static str> {
    assess_work(
        actor,
        unit,
        tile,
        restricted,
        crate::tactics::pillage::neutral_engineer_infrastructure(tile),
    )?;
    let capabilities = super::workers::capabilities(rules, unit);
    if !capabilities.remove_improvements || capabilities.survives_last_charge && unit.charges == 0 {
        return Err("unit definition or remaining charge does not allow improvement removal");
    }
    if tile
        .improvement
        .as_ref()
        .and_then(|i| rules.improvements.get(&i.kind))
        .is_some_and(|d| !d.can_remove)
    {
        return Err("improvement cannot be removed");
    }
    if tile.improvement.is_none() {
        return Err("plot has no improvement to remove");
    }
    Ok(())
}

pub(super) struct RemovalPlan {
    builder: UnitId,
    plot: PlotId,
}

pub(super) fn prepare_removal(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    builder: UnitId,
) -> Result<RemovalPlan, String> {
    let player = game.players.get(actor).ok_or("unknown player")?;
    let unit = game
        .units
        .get(builder)
        .filter(|u| u.owner == actor)
        .ok_or("worker is not owned")?;
    if !player.visible.contains(&unit.plot) {
        return Err("work plot must be visible".into());
    }
    let tile = game.board.get(unit.plot).ok_or("unknown work plot")?;
    assess_removal(
        rules,
        actor,
        unit,
        tile,
        restricted(game, builder, unit.plot),
    )?;
    Ok(RemovalPlan {
        builder,
        plot: unit.plot,
    })
}

impl RemovalPlan {
    pub(super) fn apply(self, rules: &Ruleset, game: &mut Game, events: &mut Vec<String>) {
        let changes_free_power =
            crate::environment::plot_has_renewable_improvement(game, self.plot);
        game.board.get_mut(self.plot).unwrap().improvement = None;
        if changes_free_power {
            crate::environment::refresh_plot_free_power(rules, game, self.plot);
        }
        game.units.get_mut(self.builder).unwrap().mark_activity();
        game.units.get_mut(self.builder).unwrap().movement = crate::MovementPoints::ZERO;
        events.push("Removed improvement".into());
    }
}

/// Only own-unit restrictions and currently visible local protection are projected.
fn restricted(game: &Game, unit: UnitId, plot: PlotId) -> bool {
    !super::workers::unrestricted(game, plot) || crate::trade::is_active_trader(game, unit)
}

pub(super) fn prepare<'r>(
    rules: &'r Ruleset,
    game: &Game,
    actor: PlayerId,
    builder: UnitId,
    city: CityId,
) -> Result<Plan<'r>, String> {
    let player = game.players.get(actor).ok_or("unknown player")?;
    let unit = game
        .units
        .get(builder)
        .filter(|u| u.owner == actor)
        .ok_or("harvesting worker is not owned")?;
    if !player.visible.contains(&unit.plot) {
        return Err("harvesting plot must be visible".into());
    }
    let tile = game.board.get(unit.plot).ok_or("unknown harvest plot")?;
    if tile
        .resource
        .as_deref()
        .and_then(|key| rules.resources.get(key))
        .and_then(|r| r.reveal_technology.as_ref())
        .is_some_and(|tech| {
            !player.technologies.contains(tech)
                && !tile
                    .resource
                    .as_deref()
                    .is_some_and(|key| crate::culture::resource_revealed(game, actor, key))
        })
    {
        return Err("no known harvestable resource".into());
    }
    let city_data = game.cities.get(city).ok_or("unknown beneficiary city")?;
    let (resource, harvest) = assess(
        rules,
        Site {
            actor,
            player,
            unit,
            tile,
            restricted: restricted(game, builder, unit.plot),
        },
        || beneficiary(actor, unit.plot, city_data),
    )?;
    let amount = scaled_credit(rules, game, actor, city, harvest.base_yield);
    Ok(Plan {
        builder,
        city,
        plot: unit.plot,
        resource,
        credit: Credit::quote(rules, game, city, harvest.yield_kind, amount),
    })
}

/// Project neutral own-unit and visible local work restrictions once.
pub(crate) fn observe_work(game: &Game, actor: PlayerId) -> std::collections::BTreeSet<UnitId> {
    let Some(player) = game.players.get(actor) else {
        return Default::default();
    };
    game.units
        .iter()
        .filter_map(|(id, unit)| {
            (unit.owner == actor
                && player.visible.contains(&unit.plot)
                && !restricted(game, id, unit.plot))
            .then_some(id)
        })
        .collect()
}

pub(crate) fn observed_choices(rules: &Ruleset, view: &Observation) -> Vec<Command> {
    if view
        .pending_obligations
        .iter()
        .any(|need| matches!(need, Obligation::CapturedCity(_)))
    {
        return Vec::new();
    }
    let Some(work) = &view.harvest_work else {
        return Vec::new();
    };
    let mut choices = Vec::new();
    for (builder, observed) in &view.units {
        let Some(unit) = &observed.owned else {
            continue;
        };
        if !view.visible.contains(&unit.plot) {
            continue;
        }
        let Some(tile) = view.known_tiles.get(&unit.plot) else {
            continue;
        };
        let restricted = !work.contains(builder);
        if assess_removal(rules, view.player_id, unit, tile, restricted).is_ok() {
            choices.push(Command::RemoveImprovement { builder: *builder });
        }
        for (city, observed_city) in &view.cities {
            let Some(city_data) = &observed_city.owned else {
                continue;
            };
            if assess(
                rules,
                Site {
                    actor: view.player_id,
                    player: &view.player,
                    unit,
                    tile,
                    restricted,
                },
                || beneficiary(view.player_id, unit.plot, city_data),
            )
            .is_ok()
            {
                choices.push(Command::HarvestResource {
                    builder: *builder,
                    city: *city,
                });
            }
        }
    }
    choices
}

impl<'a> Site<'a> {
    /// Borrow the local work evidence after the unit and its current plot have
    /// passed the actor ownership and visibility gates.
    pub(super) fn observed(
        actor: PlayerId,
        player: &'a Player,
        unit: &'a Unit,
        tile: &'a Plot,
        restricted: bool,
    ) -> Self {
        Self {
            actor,
            player,
            unit,
            tile,
            restricted,
        }
    }

    pub(super) fn allows(self, rules: &Ruleset, game: &Game, command: &Command) -> bool {
        match command {
            Command::RemoveImprovement { .. } => self.can_remove(rules),
            Command::HarvestResource { city, .. } => assess(rules, self, || {
                game.cities
                    .get(*city)
                    .is_some_and(|city| beneficiary(self.actor, self.unit.plot, city))
            })
            .is_ok(),
            _ => false,
        }
    }

    pub(super) fn extend_options(
        self,
        rules: &Ruleset,
        game: &Game,
        builder: UnitId,
        out: &mut Vec<Command>,
    ) {
        if self.can_remove(rules) {
            out.push(Command::RemoveImprovement { builder });
        }
        if assess(rules, self, || true).is_err() {
            return;
        }
        // Check city territories only for a harvestable site. Arena order is the
        // order used by the export, and only the actor's cities can benefit.
        out.extend(game.cities.iter().filter_map(|(city, data)| {
            beneficiary(self.actor, self.unit.plot, data)
                .then_some(Command::HarvestResource { builder, city })
        }));
    }

    fn can_remove(self, rules: &Ruleset) -> bool {
        assess_removal(rules, self.actor, self.unit, self.tile, self.restricted).is_ok()
    }
}

impl Plan<'_> {
    pub(super) fn apply(
        self,
        rules: &Ruleset,
        game: &mut Game,
        actor: PlayerId,
        events: &mut Vec<String>,
    ) {
        game.board.get_mut(self.plot).unwrap().resource = None;
        super::actions::consume_charge(rules, game, self.builder);
        let kind = self.credit.kind;
        let amount = credit_yield(rules, game, actor, self.city, self.credit, events);
        crate::city_economy::assign_citizens(rules, game, self.city);
        events.push(format!(
            "Harvested {} for {amount} hundredths of {kind:?}",
            self.resource
        ));
    }
}

/// Whole-yield research, Game Speed, and governor stages, shared with feature removal.
pub(super) fn scaled_credit(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
    base: i32,
) -> i32 {
    let progress =
        crate::city_economy::research_progress_percent(rules, game.players.get(actor).unwrap());
    let developed = i128::from(base) * (100 + 9 * i128::from(progress)) / 10_000;
    let scaled = developed * i128::from(crate::environment::speed_percent(game)) / 100;
    let credited = scaled * (100 + i128::from(crate::diplomacy::harvest_percent(game, city))) / 100;
    (credited.min(i128::from(i32::MAX / 100)) * 100) as i32
}

/// Apply an already quoted credit through existing gameplay callbacks.
pub(super) fn credit_yield(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city: CityId,
    credit: Credit,
    events: &mut Vec<String>,
) -> i32 {
    let Credit {
        kind,
        amount,
        production_percent,
    } = credit;
    match kind {
        HarvestYield::Food => {
            let population = game.cities.get(city).unwrap().population;
            events.extend(crate::city_economy::credit_harvest_food(
                rules, game, city, amount,
            ));
            if game.cities.get(city).unwrap().population != population {
                crate::religion::on_population_changed(game, city, population);
            }
        }
        HarvestYield::Production => {
            let credited =
                crate::production::add_harvest(rules, game, city, amount, production_percent)
                    .expect("validated production bank");
            super::complete_city_production(rules, game, city, events);
            return credited;
        }
        HarvestYield::Gold => {
            let player = game.players.get_mut(actor).unwrap();
            player.add_generated_gold_saturating(amount);
        }
    }
    amount
}
