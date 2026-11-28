//! Resource harvesting uses installed definitions and borrowed actor-known site facts.
use super::*;
use crate::{
    civilization,
    model::{City, Player, Plot, Unit},
    research::membership::{MembershipLookup, TechnologyId},
    rules::{
        FormationClass, HarvestYield, ResourceAcquisition, ResourceClass, ResourceDef,
        ResourceHarvest,
        compiled_improvements::{self, CompiledImprovements},
        compiled_resources::ResourceConstruction,
    },
};

pub(super) struct Plan<'r> {
    builder: UnitId,
    plot: PlotId,
    resource: &'r str,
    credit: Option<(CityId, Credit)>,
}

pub(super) enum Credit {
    Food(i32),
    Production(crate::production::DirectCredit),
    Gold(i32),
}

impl Credit {
    pub(super) fn quote(
        rules: &Ruleset,
        game: &Game,
        city: CityId,
        kind: HarvestYield,
        amount: i32,
    ) -> Self {
        match kind {
            HarvestYield::Food => Self::Food(amount),
            HarvestYield::Production => Self::Production(crate::production::DirectCredit::quote(
                rules, game, city, amount,
            )),
            HarvestYield::Gold => Self::Gold(amount),
        }
    }

    fn kind(&self) -> HarvestYield {
        match self {
            Self::Food(_) => HarvestYield::Food,
            Self::Production(_) => HarvestYield::Production,
            Self::Gold(_) => HarvestYield::Gold,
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

struct SiteResource<'a, 'r> {
    key: &'r str,
    definition: &'r ResourceDef,
    construction: ResourceConstruction<'r>,
    technologies: MembershipLookup<'a, TechnologyId>,
}

/// Both adapters provide borrowed facts for the same local eligibility predicate.
fn assess<'a, 'r>(
    rules: &'r Ruleset,
    site: Site<'a>,
    resource_at_site: impl FnOnce() -> Option<SiteResource<'a, 'r>>,
) -> Result<(&'r str, &'r ResourceHarvest), &'static str> {
    let Site {
        actor,
        player,
        unit,
        tile,
        restricted,
    } = site;
    assess_work(actor, unit, tile, restricted, false)?;
    if !rules.units.get_kind(&unit.kind).is_some_and(|d| {
        d.can_harvest_resources
            && (!uses_stock_credits(rules)
                || d.formation_class() == FormationClass::Civilian && unit.kind != "great_prophet")
    }) || unit.charges == 0
    {
        return Err("harvesting needs an owned capable worker with a charge and movement");
    }
    if !civilization::complete::can_harvest_resource(rules, player) {
        return Err("civilization cannot harvest resources");
    }
    if tile.improvement.is_some() {
        return Err("harvesting needs an unimproved plot");
    }
    let resource = resource_at_site().ok_or("no known harvestable resource")?;
    let harvest = resource
        .definition
        .harvest
        .as_ref()
        .filter(|_| {
            resource.construction.class == ResourceClass::Bonus
                && resource.definition.acquisition == ResourceAcquisition::Map
        })
        .ok_or("resource harvesting is unsupported for this definition")?;
    if !resource.construction.can_harvest(&resource.technologies) {
        return Err("resource harvest technology missing");
    }
    Ok((resource.key, harvest))
}

pub(super) fn uses_stock_credits(rules: &Ruleset) -> bool {
    rules.id == crate::content::STOCK_RULESET_ID
}

fn owning_city(
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
    plot_owner: Option<PlayerId>,
) -> Option<CityId> {
    if plot_owner != Some(actor) {
        return None;
    }
    game.players.get(actor)?.cities.iter().copied().find(|&id| {
        game.cities
            .get(id)
            .is_some_and(|city| beneficiary(actor, plot, city))
    })
}

pub(super) fn recipient(
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
    plot_owner: Option<PlayerId>,
) -> Option<CityId> {
    owning_city(game, actor, plot, plot_owner).or_else(|| {
        game.players
            .get(actor)?
            .cities
            .iter()
            .filter_map(|&id| {
                let city = game.cities.get(id).filter(|city| city.owner == actor)?;
                Some((id, game.board.distance(plot, city.plot)?))
            })
            .min_by_key(|&(_, distance)| distance)
            .map(|(id, _)| id)
    })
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
    compiled: Option<&CompiledImprovements<'_>>,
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
    let improvement = tile
        .improvement
        .as_ref()
        .ok_or("plot has no improvement to remove")?;
    let definition = compiled_improvements::definition(rules, compiled, &improvement.kind)
        .ok_or("unknown improvement")?;
    if !definition.can_remove {
        return Err("improvement cannot be removed");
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
        None,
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
        crate::movement::portals::detach(rules, game, self.plot);
        game.remove_improvement(self.plot);
        if changes_free_power {
            crate::environment::refresh_plot_free_power(rules, game, self.plot);
        }
        game.units.get_mut(self.builder).unwrap().mark_activity();
        game.units.get_mut(self.builder).unwrap().movement = crate::MovementPoints::ZERO;
        crate::city_economy::builder_plot_changed(rules, game, self.plot);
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
    city: Option<CityId>,
    catalog: Option<&ConstructionCatalog<'_, 'r>>,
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
    let site = Site::observed(
        actor,
        player,
        unit,
        tile,
        restricted(game, builder, unit.plot),
    );
    let resource = site.resource(rules, catalog);
    if resource.as_ref().is_some_and(|resource| {
        resource
            .construction
            .hidden_by_technology(&resource.technologies)
            && !crate::culture::resource_revealed(game, actor, resource.key)
    }) {
        return Err("no known harvestable resource".into());
    }
    let (resource, harvest) = assess(rules, site, || resource)?;
    let credit = site.credit_city(rules, game, city)?.map(|city| {
        let magnus_city = if uses_stock_credits(rules) {
            owning_city(game, actor, unit.plot, tile.owner)
        } else {
            Some(city)
        };
        let amount = scaled_credit(rules, game, actor, magnus_city, harvest.base_yield);
        (
            city,
            Credit::quote(rules, game, city, harvest.yield_kind, amount),
        )
    });
    Ok(Plan {
        builder,
        plot: unit.plot,
        resource,
        credit,
    })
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

    fn resource<'r>(
        self,
        rules: &'r Ruleset,
        catalog: Option<&ConstructionCatalog<'_, 'r>>,
    ) -> Option<SiteResource<'a, 'r>> {
        let kind = self.tile.resource.as_ref()?;
        let (key, definition) = rules.resources.get_key_value(kind.as_str())?;
        let (construction, technologies) = match catalog {
            Some(catalog) => (
                catalog.resources().construction(kind)?,
                catalog.technology_completions(self.player),
            ),
            None => (
                ResourceConstruction::by_name(definition),
                MembershipLookup::ByName(&self.player.technologies),
            ),
        };
        Some(SiteResource {
            key,
            definition,
            construction,
            technologies,
        })
    }

    pub(super) fn allows(
        self,
        rules: &Ruleset,
        game: &Game,
        command: &Command,
        catalog: Option<&ConstructionCatalog<'_, '_>>,
    ) -> bool {
        match command {
            Command::RemoveImprovement { .. } => self.can_remove(rules, catalog),
            Command::HarvestResource { city, .. } => {
                assess(rules, self, || self.resource(rules, catalog)).is_ok()
                    && self.credit_city(rules, game, *city).is_ok()
            }
            _ => false,
        }
    }

    pub(super) fn extend_options(
        self,
        rules: &Ruleset,
        game: &Game,
        builder: UnitId,
        out: &mut Vec<Command>,
        catalog: Option<&ConstructionCatalog<'_, '_>>,
    ) {
        if self.can_remove(rules, catalog) {
            out.push(Command::RemoveImprovement { builder });
        }
        if assess(rules, self, || self.resource(rules, catalog)).is_err() {
            return;
        }
        if uses_stock_credits(rules) {
            let city = recipient(game, self.actor, self.unit.plot, self.tile.owner);
            out.push(Command::HarvestResource { builder, city });
        } else {
            out.extend(game.cities.iter().filter_map(|(city, data)| {
                beneficiary(self.actor, self.unit.plot, data).then_some(Command::HarvestResource {
                    builder,
                    city: Some(city),
                })
            }));
        }
    }

    fn credit_city(
        self,
        rules: &Ruleset,
        game: &Game,
        requested: Option<CityId>,
    ) -> Result<Option<CityId>, &'static str> {
        if uses_stock_credits(rules) {
            let selected = recipient(game, self.actor, self.unit.plot, self.tile.owner);
            if requested.is_some() && requested != selected {
                return Err("city is not the harvest recipient");
            }
            return Ok(selected);
        }
        requested
            .filter(|&id| {
                game.cities
                    .get(id)
                    .is_some_and(|city| beneficiary(self.actor, self.unit.plot, city))
            })
            .map(Some)
            .ok_or("harvesting needs the beneficiary city's territory")
    }

    fn can_remove(self, rules: &Ruleset, catalog: Option<&ConstructionCatalog<'_, '_>>) -> bool {
        assess_removal(
            rules,
            self.actor,
            self.unit,
            self.tile,
            self.restricted,
            catalog.map(ConstructionCatalog::improvements),
        )
        .is_ok()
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
        crate::resources::note_luxury_plot_change(game, self.plot);
        crate::resources::reconcile_luxury_amenities(rules, game);
        let stock = uses_stock_credits(rules);
        if !stock {
            super::actions::consume_charge(rules, game, self.builder);
        }
        if let Some((city, credit)) = self.credit {
            let kind = credit.kind();
            let amount = credit_yield(rules, game, actor, city, credit, events);
            crate::city_economy::assign_citizens(rules, game, city);
            events.push(format!(
                "Harvested {} for {amount} hundredths of {kind:?}",
                self.resource
            ));
        } else {
            events.push(format!("Harvested {}", self.resource));
        }
        if stock {
            super::actions::consume_charge(rules, game, self.builder);
        }
    }
}

/// Whole-yield research, Game Speed, and governor stages, shared with feature removal.
pub(super) fn scaled_credit(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    magnus_city: Option<CityId>,
    base: i32,
) -> i32 {
    let progress =
        crate::city_economy::research_progress_percent(rules, game.players.get(actor).unwrap());
    let developed = i128::from(base) * (100 + 9 * i128::from(progress)) / 10_000;
    let scaled = developed * i128::from(crate::environment::speed_percent(game)) / 100;
    let magnus_percent =
        magnus_city.map_or(0, |city| crate::diplomacy::harvest_percent(game, city));
    let credited = scaled * (100 + i128::from(magnus_percent)) / 100;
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
    match credit {
        Credit::Food(amount) => {
            let population = game.cities.get(city).unwrap().population;
            events.extend(crate::city_economy::credit_harvest_food(
                rules, game, city, amount,
            ));
            if !crate::city_economy::uses_stored_workforce(rules)
                && game.cities.get(city).unwrap().population != population
            {
                crate::religion::on_population_changed(game, city, population);
            }
            amount
        }
        Credit::Production(work) => {
            let credited = work
                .apply(rules, game, city)
                .expect("validated production bank");
            super::complete_city_production(rules, game, city, events);
            credited
        }
        Credit::Gold(amount) => {
            credit_gold(rules, game, actor, amount);
            amount
        }
    }
}

pub(super) fn credit_gold(rules: &Ruleset, game: &mut Game, actor: PlayerId, amount: i32) {
    let player = game.players.get_mut(actor).unwrap();
    if uses_stock_credits(rules) {
        player.gold.add_yield_cents(i64::from(amount));
    } else {
        player.add_generated_gold_saturating(amount);
    }
}
