//! Derived gameplay values. All queries are pure and consume no RNG.
use crate::model::BuildingKind;
#[cfg(test)]
use crate::model::CivilizationKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
#[cfg(test)]
use crate::model::LeaderKind;
#[cfg(test)]
use crate::model::PlayerCivilization;
use crate::research::membership::TechnologyId;
use crate::research::{ResearchKey, membership::CivicId};
pub mod construction;
pub(crate) mod district_adjacency;
pub mod housing;
pub mod improvement_adjacency;
pub mod movement;
mod recurring_research;

use std::{
    borrow::Borrow,
    cell::{LazyCell, OnceCell},
    collections::{BTreeMap, BTreeSet},
};

use crate::city_economy::{BorderCulture, HappinessLevel, amenity_demand};
use crate::civilization::{self, ContentKind};
use crate::engine::Currency;
use crate::formation_production::pricing::{
    MercenaryCompanies, ProductionBasis, building_faith_purchase, has_stock_unit_progression,
    research_scaled_unit_production, stock_unit_production, uses_stock_formations,
    uses_stock_nihang_basis,
};
use crate::geography::{NaturalWonderYieldSources, PlotWonders, wonder_yield_sources};
use crate::modifier::{
    Adjustments, Context, DistrictAdjacencyFacts, DistrictAdjacencyModifiers, Effect, Modifier,
    PoweredBuildingAmenities, RegionalBuildingAmenities, Target, WonderChannel, city_modifiers,
    city_state_production,
};
use crate::ordinary_content::ActivePolicySources;
use crate::production::{BuildProduction, ProductionWork};
use crate::resources::ResourceBalances;
use crate::rules::compiled_improvements::CompiledImprovements;
use crate::trade::CityTradeRouteIndex;
use crate::{ids::*, model::*, rules::*, yields::Yields};

pub(crate) use recurring_research::RecurringResearchIncome;
pub use recurring_research::{
    apply_recurring_culture, apply_recurring_science, player_recurring_culture,
    player_recurring_science, recurring_culture_percent, recurring_science_percent,
};

pub fn is_water(plot: &Plot) -> bool {
    matches!(plot.terrain, Terrain::Coast | Terrain::Ocean)
}
/// Surface water open to vessels before technology and border checks.
pub(crate) fn is_navigable_water(plot: &Plot) -> bool {
    is_water(plot) && plot.feature != Some(Feature::Ice)
}
pub fn is_passable_land(plot: &Plot) -> bool {
    !is_water(plot) && plot.terrain != Terrain::Mountain
}

const CITY_WORK_RADIUS: u32 = 3;

pub fn workable_plots(game: &Game, city: CityId) -> Vec<PlotId> {
    workable_plots_inner(None, game, city)
}
pub fn workable_plots_with_rules(rules: &Ruleset, game: &Game, city: CityId) -> Vec<PlotId> {
    workable_plots_inner(Some(rules), game, city)
}
pub(crate) fn is_workable_plot_with_rules(
    rules: &Ruleset,
    game: &Game,
    city: &City,
    plot: PlotId,
) -> bool {
    city.territory.contains(&plot)
        && workable_city_plot(Some(rules), game, city, plot, || {
            city_can_work_mountains(rules, game, city)
        })
}
fn city_can_work_mountains(rules: &Ruleset, game: &Game, city: &City) -> bool {
    game.players
        .get(city.owner)
        .is_some_and(|p| crate::civilization::traits::can_work_mountains(rules, p))
}
fn workable_plots_inner(rules: Option<&Ruleset>, game: &Game, city_id: CityId) -> Vec<PlotId> {
    let Some(city) = game.cities.get(city_id) else {
        return Vec::new();
    };
    let board = &game.board;
    if city.plot.index() >= board.plots.len() {
        return Vec::new();
    }
    let Some(geometry) = crate::hex::HexGeometry::new(board.width, board.height, board.wrap_x)
    else {
        return Vec::new();
    };
    let Some(&first) = city.territory.first() else {
        return Vec::new();
    };
    let &last = city.territory.last().unwrap();
    let mountains =
        LazyCell::new(|| rules.is_some_and(|rules| city_can_work_mountains(rules, game, city)));
    let footprint_size = 1 + 3 * CITY_WORK_RADIUS * (CITY_WORK_RADIUS + 1);
    let mut plots = Vec::with_capacity(city.territory.len().min(footprint_size as usize));

    geometry.visit_radius_row_spans(city.plot, CITY_WORK_RADIUS, first..=last, |first, last| {
        for &plot in city
            .territory
            .range(first..)
            .take_while(|&&plot| plot <= last)
        {
            if !crate::production::wonder_site_reserved(game, plot)
                && workable_city_tile(rules, game, city, plot, || *mountains)
            {
                plots.push(plot);
            }
        }
    });
    plots
}
fn workable_city_plot(
    rules: Option<&Ruleset>,
    game: &Game,
    city: &City,
    plot: PlotId,
    mountains: impl FnOnce() -> bool,
) -> bool {
    !crate::production::wonder_site_reserved(game, plot)
        && game
            .board
            .distance(city.plot, plot)
            .is_some_and(|d| d <= CITY_WORK_RADIUS)
        && workable_city_tile(rules, game, city, plot, mountains)
}
fn workable_city_tile(
    rules: Option<&Ruleset>,
    game: &Game,
    city: &City,
    plot: PlotId,
    mountains: impl FnOnce() -> bool,
) -> bool {
    game.board.get(plot).is_some_and(|plot| match rules {
        Some(rules) => workable_plot_with_mountain_check(rules, city.owner, plot, mountains),
        None => workable_plot_from_facts(city.owner, plot, false),
    })
}
pub fn workable_plot_from_facts(owner: PlayerId, plot: &Plot, can_work_mountains: bool) -> bool {
    plot.owner == Some(owner)
        && plot.feature != Some(Feature::Ice)
        && (can_work_mountains || plot.terrain != Terrain::Mountain)
        && plot.district.is_none()
        && plot.wonder.is_none()
        && !plot.improvement.as_ref().is_some_and(|i| {
            matches!(
                i.kind,
                ImprovementKind::NazcaLine | ImprovementKind::SkiResort
            )
        })
}

/// Rules-aware tile workability, including custom improvement permissions.
pub fn workable_plot_from_facts_with_rules(
    rules: &Ruleset,
    owner: PlayerId,
    plot: &Plot,
    can_work_mountains: bool,
) -> bool {
    workable_plot_with_mountain_check(rules, owner, plot, || can_work_mountains)
}

pub(crate) fn workable_plot_with_mountain_check(
    rules: &Ruleset,
    owner: PlayerId,
    plot: &Plot,
    can_work_mountains: impl FnOnce() -> bool,
) -> bool {
    plot.owner == Some(owner)
        && plot.feature != Some(Feature::Ice)
        && plot.district.is_none()
        && plot.wonder.is_none()
        && (plot.terrain != Terrain::Mountain || can_work_mountains())
        && !plot.improvement.as_ref().is_some_and(|i| {
            i.kind == ImprovementKind::NazcaLine
                || rules.improvements.get(i.kind).is_some_and(|d| !d.workable)
        })
}

pub fn housing(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    housing::whole(rules, game, city)
}
/// Net Amenities after population demand.
pub fn amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    amenities_with_base_adjustment(rules, game, city, 0)
}

/// The first City-State build is scored before its capital buildings are granted.
pub(crate) fn amenities_before_palace(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    amenities_with_base_adjustment(rules, game, city, -palace_amenities(game, city))
}

fn amenities_with_base_adjustment(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    adjustment: i32,
) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let context = CityAmenities::new(rules, game, c.owner);
    city_amenities_with_luxuries(
        rules,
        game,
        city,
        c,
        &context,
        None,
        None,
        |powered, inputs| {
            let mut balance = non_luxury_amenities(rules, game, city, c, powered, inputs, None);
            balance.base = balance.base.saturating_add(adjustment);
            balance
        },
    )
}

pub fn happiness(rules: &Ruleset, game: &Game, city: CityId) -> HappinessLevel {
    HappinessLevel::from_amenities(amenities(rules, game, city))
}

#[derive(Clone, Copy)]
struct AmenityBalance {
    base: i32,
    park_luxury_priority_delta: i32,
    local_luxuries: i32,
    add: i32,
    percent: i32,
}

impl AmenityBalance {
    fn allocation_score(self) -> i32 {
        apply_percent(
            self.base
                .saturating_add(self.park_luxury_priority_delta)
                .saturating_add(self.add),
            self.percent,
        )
    }

    fn with_luxuries(self, luxuries: i32) -> i32 {
        apply_percent(
            self.base
                .saturating_add(self.local_luxuries)
                .saturating_add(luxuries)
                .saturating_add(self.add),
            self.percent,
        )
    }
}

struct CityAmenityModifiers<'a> {
    wonders: Adjustments,
    modifier_amenities: i32,
    inputs: CityAmenityInputs,
    policies: Option<&'a ActivePolicySources<'a>>,
}

struct CityAmenityInputs {
    war_weariness: i32,
    regional_buildings: Option<i32>,
}

fn non_luxury_amenities(
    rules: &Ruleset,
    game: &Game,
    city_id: CityId,
    city: &City,
    powered: &PoweredBuildingAmenities<'_>,
    inputs: CityAmenityInputs,
    policies: Option<&ActivePolicySources<'_>>,
) -> AmenityBalance {
    let modifier_amenities = local_amenity_modifiers(rules, game, city_id, city, policies);
    non_luxury_amenities_with_modifiers(
        rules,
        game,
        city_id,
        city,
        powered,
        CityAmenityModifiers {
            wonders: city_modifiers(rules, game, city_id, WonderChannel::Amenities),
            modifier_amenities,
            inputs,
            policies,
        },
    )
}

fn local_amenity_modifiers(
    rules: &Ruleset,
    game: &Game,
    city_id: CityId,
    city: &City,
    policies: Option<&ActivePolicySources<'_>>,
) -> i32 {
    let modifiers = collect_local_amenity_modifiers(rules, game, city_id, city, policies);
    if modifiers.is_empty() {
        return 0;
    }
    let context = city_context(game, city);
    modifiers
        .into_iter()
        .filter_map(|m| match m.effect {
            Effect::Amenities(v) if m.condition.matches(&context) => Some(v),
            _ => None,
        })
        .sum()
}

fn collect_local_amenity_modifiers<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city_id: CityId,
    city: &'a City,
    policies: Option<&ActivePolicySources<'a>>,
) -> Vec<&'a Modifier> {
    // A detached city can supply the recipient facts while sources still come from Game.
    let local = game
        .board
        .get(city.plot)
        .is_some_and(|plot| plot.city == Some(city_id) && plot.owner == Some(city.owner))
        .then_some(city_id)
        .filter(|&id| {
            game.cities
                .get(id)
                .is_some_and(|source| std::ptr::eq(source, city))
        });
    collect_modifiers(
        rules,
        game,
        city.owner,
        Some(city),
        ModifierScope::CityAmenities(local),
        policies,
    )
}

fn palace_amenities(game: &Game, city: CityId) -> i32 {
    2 * i32::from(crate::capital::has_operational_palace(game, city))
}

fn non_luxury_amenities_with_modifiers(
    rules: &Ruleset,
    game: &Game,
    city_id: CityId,
    city: &City,
    powered: &PoweredBuildingAmenities<'_>,
    modifiers: CityAmenityModifiers<'_>,
) -> AmenityBalance {
    let mut total = city.amenities_bonus + palace_amenities(game, city_id);
    for id in &city.districts {
        let Some(d) = game.districts.get(*id) else {
            continue;
        };
        if crate::production::district_operational(d) {
            total += rules.districts.get(d.kind).map_or(0, |d| d.amenities);
        }
        for b in d.intact_buildings() {
            total += rules.buildings.get(b).map_or(0, |b| b.amenities);
        }
    }
    // A projected recipient can supply a different territory. The special
    // improvement rules use the live city's plots and owner's Civics.
    let live_territory = game
        .cities
        .get(city_id)
        .is_some_and(|live| std::ptr::eq(live, city));
    let mut special_improvements = crate::diplomacy::SpecialImprovementAmenities::default();
    for &plot in &city.territory {
        if let Some(improvement) = game
            .board
            .get(plot)
            .and_then(|plot| plot.improvement.as_ref())
            && !improvement.pillaged
        {
            total += rules
                .improvements
                .get(improvement.kind)
                .map_or(0, |def| def.amenities);
            if live_territory {
                special_improvements.add_intact(game, plot, improvement.kind);
            }
        }
    }
    let special_improvement_amenities = if live_territory {
        special_improvements.total(game, city.owner)
    } else {
        crate::diplomacy::special_improvement_amenities(game, city_id)
    };
    for (kind, id) in game.world.operational_wonders() {
        if game.cities.get(*id).is_some_and(|c| c.plot == city.plot) {
            total += rules.wonders.get(*kind).map_or(0, |d| d.amenities);
        }
    }
    let (trait_amenities, trait_luxuries) =
        crate::civilization::traits::amenity_sources(rules, game, city_id);
    let park_amenities = crate::culture::park_amenity_state(rules, game, city_id);
    total += modifiers.modifier_amenities
        + crate::geography::city_amenities(game, city_id)
        + crate::diplomacy::city_amenities(rules, game, city_id)
        + modifiers.inputs.war_weariness
        + trait_amenities
        + crate::religion::amenities(rules, game, city_id)
        + powered.for_city(city_id, city.plot)
        + crate::ordinary_content::amenities_without_luxuries_or_modifiers(
            rules,
            game,
            city_id,
            modifiers.inputs.regional_buildings,
            modifiers.policies,
        )
        + crate::diplomacy::citystate_amenities(game, city_id)
        + special_improvement_amenities
        + crate::culture::regional_bonuses(game, city_id).1
        - crate::bankruptcy::amenity_penalty(game, city.owner)
        - amenity_demand(city.population);
    AmenityBalance {
        base: total.saturating_add(park_amenities.points),
        park_luxury_priority_delta: park_amenities
            .luxury_priority_points
            .saturating_sub(park_amenities.points),
        local_luxuries: trait_luxuries
            + crate::ordinary_content::local_luxury_amenities(rules, game, city_id),
        add: modifiers.wonders.add.amenities,
        percent: modifiers.wonders.percent.amenities,
    }
}

pub fn zone_of_control(rules: &Ruleset, game: &Game, owner: PlayerId, plot: PlotId) -> bool {
    zone_of_control_for_domain(
        rules,
        game,
        owner,
        plot,
        if game.board.get(plot).is_some_and(is_water) {
            Domain::Sea
        } else {
            Domain::Land
        },
    )
}

pub fn zone_of_control_for_domain(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    plot: PlotId,
    domain: Domain,
) -> bool {
    zone_of_control_with(rules, game, owner, plot, domain, |_| true)
}

pub(crate) fn zone_of_control_with(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    plot: PlotId,
    domain: Domain,
    include: impl Fn(UnitId) -> bool,
) -> bool {
    movement::truth_zone_of_control(
        rules,
        game,
        owner,
        plot,
        movement::ZoneOfControlTarget::Military(domain),
        include,
    )
}
pub fn at_war(game: &Game, a: PlayerId, b: PlayerId) -> bool {
    a != b
        && (game
            .players
            .get(a)
            .is_some_and(|p| matches!(p.kind, PlayerKind::Barbarian | PlayerKind::FreeCities))
            || game
                .players
                .get(b)
                .is_some_and(|p| matches!(p.kind, PlayerKind::Barbarian | PlayerKind::FreeCities))
            || game.diplomacy.relation(a, b).is_some_and(|r| r.at_war))
}

/// Tile output from the authoritative board, including undiscovered deposits.
pub fn tile_yields(rules: &Ruleset, game: &Game, plot: PlotId) -> Yields {
    tile_yields_inner(rules, game, plot, |p| p.resource)
}

#[cfg(test)]
pub(crate) fn tile_yields_for_actor(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
) -> Yields {
    tile_yields_inner(rules, game, plot, |p| {
        revealed_tile_resource(rules, game, actor, p)
    })
}

pub(crate) fn revealed_tile_resource(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    tile: &Plot,
) -> Option<ResourceKind> {
    tile.resource
        .filter(|key| crate::resources::resource_revealed(rules, game, actor, *key))
}

pub(crate) fn terrain_feature_yields(p: &Plot) -> Yields {
    let mut y = match p.terrain {
        Terrain::Grassland => Yields {
            food: 200,
            ..Yields::ZERO
        },
        Terrain::Plains => Yields {
            food: 100,
            production: 100,
            ..Yields::ZERO
        },
        Terrain::Tundra => Yields {
            food: 100,
            ..Yields::ZERO
        },
        Terrain::Coast => Yields {
            food: 100,
            gold: 100,
            ..Yields::ZERO
        },
        Terrain::Ocean => Yields {
            food: 100,
            ..Yields::ZERO
        },
        _ => Yields::ZERO,
    };
    if p.hills {
        y.production += 100;
    }
    match p.feature {
        Some(Feature::Woods) => y.production += 100,
        Some(Feature::Rainforest | Feature::Marsh) => y.food += 100,
        Some(Feature::Floodplains) if p.terrain == Terrain::Desert => y.food += 200,
        Some(Feature::Oasis) => {
            y.food += 300;
            y.gold += 100;
        }
        Some(Feature::Reef) => {
            y.food += 100;
            y.science += 100;
        }
        Some(Feature::Geothermal) => y.science += 100,
        _ => {}
    }
    y
}

struct PlotYieldOwner<'a> {
    player: &'a Player,
    abilities: [&'a [civilization::Ability]; 2],
    traits: civilization::traits::RuleTraits,
}

#[derive(Default)]
struct PlotYieldContext<'a, 'g> {
    policies: Option<&'a ActivePolicySources<'g>>,
    improvements: Option<&'a CompiledImprovements>,
    owner: Option<&'a PlotYieldOwner<'g>>,
    scope: PlotYieldScope<'a, 'g>,
}

#[derive(Default)]
enum PlotYieldScope<'a, 'g> {
    #[default]
    Board,
    City {
        wonders: &'a NaturalWonderYieldSources,
        buildings: &'a crate::ordinary_content::PreparedPlotBuildingYields<'g>,
    },
    Border(
        BorderPlotFacts<'a>,
        crate::environment::BorderPlotEnvironment<'g>,
    ),
}

pub(crate) struct BorderPlotFacts<'a> {
    pub(crate) wonders: Option<PlotWonders>,
    pub(crate) neighbors: &'a [PlotId],
}

/// Yield for an unclaimed border candidate, using the nominating player's resource visibility.
pub(crate) fn unclaimed_border_plot_yields(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    tile: &Plot,
    revealed_resource: Option<ResourceKind>,
    facts: BorderPlotFacts<'_>,
) -> Yields {
    debug_assert!(
        tile.owner.is_none()
            && tile.city.is_none()
            && tile.district.is_none()
            && tile.wonder.is_none()
    );
    if tile.feature == Some(Feature::Ice) {
        return Yields::ZERO;
    }
    let Some(environment) = crate::environment::BorderPlotEnvironment::read(game, plot) else {
        return Yields::ZERO;
    };
    tile_yields_after_hazards(
        rules,
        game,
        plot,
        tile,
        || revealed_resource,
        false,
        PlotYieldContext {
            scope: PlotYieldScope::Border(facts, environment),
            ..PlotYieldContext::default()
        },
    )
}

fn plot_yields_blocked_by_hazards(game: &Game, plot: PlotId) -> bool {
    crate::air::fallout_at(game, plot) || crate::environment::flood_at(game, plot)
}

fn tile_yields_inner(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    resource: impl FnOnce(&Plot) -> Option<ResourceKind>,
) -> Yields {
    let Some(p) = game.board.get(plot) else {
        return Yields::ZERO;
    };
    if plot_yields_blocked_by_hazards(game, plot) {
        return Yields::ZERO;
    }
    tile_yields_after_hazards(
        rules,
        game,
        plot,
        p,
        || resource(p),
        false,
        PlotYieldContext::default(),
    )
}

// Flight uses the same conditional bonuses, excluding intrinsic map yields.
fn tile_yields_after_hazards(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    p: &Plot,
    resource: impl FnOnce() -> Option<ResourceKind>,
    flight: bool,
    context: PlotYieldContext<'_, '_>,
) -> Yields {
    if p.feature == Some(Feature::Ice) {
        return Yields::ZERO;
    }
    let prepared_wonders = match &context.scope {
        PlotYieldScope::Board => None,
        PlotYieldScope::City { wonders, .. } => wonders.at(game, plot, p),
        PlotYieldScope::Border(facts, _) => facts.wonders,
    };
    let on_board = matches!(context.scope, PlotYieldScope::Board);
    let wonder = if on_board {
        crate::geography::natural_wonder_at(game, plot).map(|(_, kind)| kind)
    } else {
        prepared_wonders.and_then(|wonders| wonders.kind)
    };
    let contextual = || match context.owner {
        Some(owner) => civilization::traits::contextual_plot_yields_for(
            rules,
            game,
            plot,
            p,
            owner.player,
            &owner.traits,
            match &context.scope {
                PlotYieldScope::City { buildings, .. } => buildings.for_feature(plot, p, wonder),
                _ => crate::ordinary_content::canonical_feature_plot_yields(
                    rules, game, plot, p, wonder,
                ),
            },
        ),
        None => {
            civilization::traits::contextual_plot_yields_with_wonder(rules, game, plot, p, || {
                wonder
            })
        }
    };
    let wonder_yields = |wonder| {
        if on_board {
            crate::geography::tile_yields_with_wonder(game, plot, wonder)
        } else {
            prepared_wonders.map_or(Yields::ZERO, |wonders| wonders.yields)
        }
    };
    if let Some(wonder) = wonder {
        if flight {
            return Yields::ZERO;
        }
        return wonder_yields(Some(wonder)) + contextual();
    }
    if p.terrain == Terrain::Mountain {
        return contextual();
    }
    let mut y = Yields::ZERO;
    if !flight {
        y = terrain_feature_yields(p);
        if let Some(resource) = resource().and_then(|key| rules.resources.get(key)) {
            y += resource.yields;
        }
    }
    if let Some(i) = &p.improvement
        && !i.pillaged
        && let Some(def) = context
            .improvements
            .unwrap_or(&rules.improvements)
            .get(i.kind)
    {
        y += def.yields;
        let neighbors = match &context.scope {
            PlotYieldScope::Border(facts, _) => Some(facts.neighbors),
            _ => None,
        };
        y += improvement_adjacency::effects_with_neighbors(rules, game, plot, def, neighbors).0;
        y += improvement_adjacency::context_yields_for(game, plot, p, def);
    }
    if p.city.is_some() {
        y.food = y.food.max(200);
        y.production = y.production.max(100);
    } else if p.district.is_some()
        || p.wonder.is_some()
        || crate::production::wonder_site_reserved(game, plot)
    {
        return Yields::ZERO;
    }
    if let Some(player) = context
        .owner
        .map(|owner| owner.player)
        .or_else(|| p.owner.and_then(|id| game.players.get(id)))
    {
        y += match context.owner {
            Some(owner) => {
                civilization::plot_yields_from_abilities(owner.abilities.into_iter().flatten(), p)
            }
            None => civilization::plot_yields(rules, player, p),
        };
        y += crate::standard_rules::improvement_yield_bonus(player, p);
        y += crate::religion::plot_yields(rules, game, p.owner.unwrap(), plot);
    }
    y += crate::culture::corporation_tile_yields(game, plot);
    if !flight {
        y += wonder_yields(None);
        y += match &context.scope {
            PlotYieldScope::Border(_, environment) => environment.yield_adjustment(game, plot, p),
            _ => crate::environment::plot_yield_adjustment(game, plot),
        };
    }
    y += contextual();
    y
}
pub fn city_yields(rules: &Ruleset, game: &Game, id: CityId) -> Yields {
    city_yield_facts(rules, game, id).map_or(Yields::ZERO, |facts| facts.yields)
}

pub(crate) fn city_food(rules: &Ruleset, game: &Game, id: CityId) -> i32 {
    game.cities.get(id).map_or(0, |city| {
        city_food_inner(rules, game, id, city, CityYieldContext::default(), None)
    })
}

pub(crate) struct CityYieldFacts {
    pub(crate) yields: Yields,
    pub(crate) happiness: HappinessLevel,
    pub(crate) wonder_modifiers: Adjustments,
    pub(crate) build_production: BuildProduction,
    pub(crate) stock_gold_q8: i32,
    pub(crate) stock_faith_q8: i32,
    pub(crate) stock_science_q8: i32,
    pub(crate) stock_culture_q8: i32,
}

impl CityYieldFacts {
    pub(crate) fn border_culture(&self, _rules: &Ruleset) -> BorderCulture {
        BorderCulture::from_raw_q8(i64::from(self.stock_culture_q8))
    }
}

pub(crate) fn city_yield_facts(rules: &Ruleset, game: &Game, id: CityId) -> Option<CityYieldFacts> {
    let city = game.cities.get(id)?;
    Some(city_yields_inner(
        rules,
        game,
        id,
        city,
        CityYieldContext::default(),
        None,
    ))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct CityBuildBaseYields {
    pub(crate) production_q8: i64,
    pub(crate) gold_q8: i32,
    pub(crate) science_q8: i32,
    pub(crate) culture_q8: i32,
    pub(crate) faith_q8: i32,
}

/// Sample stock yield components before post-project and final trait conversions,
/// with city-level percentages zeroed.
pub(crate) fn city_build_base_yields(
    rules: &Ruleset,
    game: &Game,
    id: CityId,
) -> Option<CityBuildBaseYields> {
    let city = game.cities.get(id)?;
    let snapshot = WorkedPlotYieldSnapshot::default();
    let policies = ActivePolicySources::new(rules, game, city.owner);
    let compose = worked_plot_yields_with_sources(rules, game, id, city, None, Some(&policies));
    let plot_yields = |plot| snapshot.read_or_compose(plot, &compose);
    let mut inputs = city_yield_inputs(
        rules,
        game,
        id,
        city,
        CityYieldContext {
            policies: Some(&policies),
            ..CityYieldContext::default()
        },
        CityYieldScope::All,
        &plot_yields,
    );
    let mut yields = inputs.initial;
    // Older saves can project their workforce from the current city conditions.
    crate::city_economy::add_citizen_yields(rules, game, id, &inputs, &plot_yields, &mut yields);
    inputs.percent = Yields::ZERO;
    inputs.city_yield_percent = 100;
    inputs.loyalty_percent = 100;
    inputs.stock_loyalty_yield_percent = 0;
    inputs.difficulty_production_percent = 0;
    inputs.difficulty_research_faith_percent = 0;
    inputs.happiness_yields = 0;
    inputs.typed_production_percent = 0;
    let (_, production, stock) =
        inputs.before_projects(rules, game, id, yields, CityYieldScope::CityBuild);
    Some(CityBuildBaseYields {
        production_q8: production.category.raw_q8(),
        gold_q8: stock.gold_q8,
        science_q8: stock.science_q8,
        culture_q8: stock.culture_q8,
        faith_q8: stock.faith_q8,
    })
}

/// Sample yields in the supplied city order from a single immutable game state.
pub(crate) fn owner_city_yields<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    cities: &'a [CityId],
) -> impl Iterator<Item = (CityId, Yields)> + 'a {
    owner_city_yield_facts(rules, game, owner, cities).map(|(id, facts)| (id, facts.yields))
}

/// Owner-wide inputs shared by opening income and sequential city settlement.
pub(crate) struct CitySettlementQueries<'r> {
    improvements: Option<&'r CompiledImprovements>,
    owner: PlayerId,
    luxuries: OnceCell<LuxuryAllocation>,
    trade_routes: OnceCell<CityTradeRouteIndex>,
}

impl<'r> CitySettlementQueries<'r> {
    pub(crate) fn new(owner: PlayerId, improvements: Option<&'r CompiledImprovements>) -> Self {
        Self {
            owner,
            improvements,
            luxuries: OnceCell::new(),
            trade_routes: OnceCell::new(),
        }
    }

    pub(crate) fn invalidate_amenities(&mut self) {
        self.luxuries.take();
    }

    fn context<'a, 'g>(
        &'a self,
        game: &Game,
        cities: &[CityId],
        city: &City,
        amenities: Option<&'a CityAmenities<'g>>,
        policies: Option<&'a ActivePolicySources<'g>>,
    ) -> CityYieldContext<'a, 'g>
    where
        'r: 'g,
    {
        let owner_amenities = city.owner == self.owner;
        CityYieldContext {
            improvements: self.improvements,
            amenities: amenities.filter(|_| owner_amenities),
            policies: policies.filter(|_| owner_amenities),
            luxuries: owner_amenities.then_some(&self.luxuries),
            trade_routes: (cities.len() > 1).then(|| {
                self.trade_routes
                    .get_or_init(|| CityTradeRouteIndex::new(game, cities))
            }),
        }
    }

    /// Batch opening yields from one immutable game state.
    pub(crate) fn opening_yields<'a>(
        &'a self,
        rules: &'a Ruleset,
        game: &'a Game,
        cities: &'a [CityId],
        policies: &'a ActivePolicySources<'a>,
    ) -> impl Iterator<Item = (CityId, CityYieldFacts)> + 'a {
        owner_city_yield_facts_inner(rules, game, cities, self, policies)
    }

    /// Read current yields before Production.
    pub(crate) fn city_yields_before_production(
        &self,
        rules: &Ruleset,
        game: &Game,
        cities: &[CityId],
        id: CityId,
        snapshot: &WorkedPlotYieldSnapshot,
    ) -> (Yields, BuildProduction, BorderCulture) {
        let city = game.cities.get(id).expect("settling city exists");
        let context = self.context(game, cities, city, None, None);
        let facts = city_yields_inner(rules, game, id, city, context, Some(snapshot));
        let border_culture = facts.border_culture(rules);
        (facts.yields, facts.build_production, border_culture)
    }

    /// Read current Food after Production changes the workforce or yield sources.
    pub(crate) fn city_food(
        &self,
        rules: &Ruleset,
        game: &Game,
        cities: &[CityId],
        id: CityId,
        snapshot: &WorkedPlotYieldSnapshot,
    ) -> i32 {
        let city = game.cities.get(id).expect("settling city exists");
        let context = self.context(game, cities, city, None, None);
        city_food_inner(rules, game, id, city, context, Some(snapshot))
    }

    /// Read current Culture after growth changes the workforce.
    pub(crate) fn city_border_culture(
        &self,
        rules: &Ruleset,
        game: &Game,
        cities: &[CityId],
        id: CityId,
        snapshot: &WorkedPlotYieldSnapshot,
    ) -> BorderCulture {
        let city = game.cities.get(id).expect("settling city exists");
        let context = self.context(game, cities, city, None, None);
        city_yields_inner(rules, game, id, city, context, Some(snapshot)).border_culture(rules)
    }
}

#[derive(Default)]
struct CityYieldContext<'a, 'g> {
    policies: Option<&'a ActivePolicySources<'g>>,
    improvements: Option<&'g CompiledImprovements>,
    amenities: Option<&'a CityAmenities<'g>>,
    luxuries: Option<&'a OnceCell<LuxuryAllocation>>,
    trade_routes: Option<&'a CityTradeRouteIndex>,
}

/// Recurring unit, district and building Gold costs in hundredths.
pub(crate) fn owner_gold_maintenance(rules: &Ruleset, game: &Game, owner: PlayerId) -> i32 {
    let Some(player) = game
        .players
        .get(owner)
        .filter(|p| p.kind.uses_gold_budget())
    else {
        return 0;
    };
    let mut maintenance = crate::unit_economy::total_gold_maintenance(rules, game, owner);
    for &city_id in &player.cities {
        let Some(city) = game.cities.get(city_id).filter(|city| city.owner == owner) else {
            continue;
        };
        let mut paid_types = BTreeSet::new();
        for district in city.districts.iter().filter_map(|&id| {
            game.districts
                .get(id)
                .filter(|district| district.city == city_id)
        }) {
            if crate::production::district_operational(district)
                && let Some(definition) = rules.districts.get(district.kind)
                && definition.maintenance > 0
                && paid_types.insert(district.kind)
            {
                maintenance = maintenance.saturating_add(definition.maintenance);
            }
            for key in district.intact_buildings() {
                let Some(definition) = rules.buildings.get(key) else {
                    continue;
                };
                let base = definition.maintenance;
                let cost = if key == BuildingKind::FloodBarrier {
                    if !district.building_operational(key) {
                        continue;
                    }
                    crate::environment::flood_barrier_maintenance(game, city_id, base)
                } else {
                    base
                };
                maintenance = maintenance.saturating_add(cost);
            }
        }
    }
    maintenance
}

pub(crate) fn owner_city_yield_facts<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    cities: &'a [CityId],
) -> impl Iterator<Item = (CityId, CityYieldFacts)> + 'a {
    owner_city_yield_facts_inner(
        rules,
        game,
        cities,
        CitySettlementQueries::new(owner, None),
        ActivePolicySources::new(rules, game, owner),
    )
}

fn owner_city_yield_facts_inner<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    cities: &'a [CityId],
    queries: impl Borrow<CitySettlementQueries<'a>> + 'a,
    policies: impl Borrow<ActivePolicySources<'a>> + 'a,
) -> impl Iterator<Item = (CityId, CityYieldFacts)> + 'a {
    let owner_amenities = CityAmenities::new(rules, game, queries.borrow().owner);
    cities.iter().copied().filter_map(move |id| {
        let city = game.cities.get(id)?;
        let context = queries.borrow().context(
            game,
            cities,
            city,
            Some(&owner_amenities),
            Some(policies.borrow()),
        );
        Some((id, city_yields_inner(rules, game, id, city, context, None)))
    })
}

fn city_yields_inner<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    id: CityId,
    c: &'a City,
    context: CityYieldContext<'_, 'a>,
    snapshot: Option<&WorkedPlotYieldSnapshot>,
) -> CityYieldFacts {
    let projected = WorkedPlotYieldSnapshot::default();
    let snapshot = snapshot.or_else(|| c.workforce.is_none().then_some(&projected));
    let standalone_policies = LazyCell::new(|| ActivePolicySources::new(rules, game, c.owner));
    let policies = context.policies.unwrap_or_else(|| &*standalone_policies);
    let context = CityYieldContext {
        policies: Some(policies),
        ..context
    };
    let compose =
        worked_plot_yields_with_sources(rules, game, id, c, context.improvements, context.policies);
    let plot_yields = |plot| match snapshot {
        Some(snapshot) => snapshot.read_or_compose(plot, &compose),
        None => compose(plot),
    };
    let inputs = city_yield_inputs(
        rules,
        game,
        id,
        c,
        context,
        CityYieldScope::All,
        &plot_yields,
    );
    let mut yields = inputs.initial;
    crate::city_economy::add_citizen_yields(rules, game, id, &inputs, &plot_yields, &mut yields);
    let (yields, build_production, stock_yields) = inputs.finish(rules, game, id, yields);
    CityYieldFacts {
        yields,
        build_production,
        stock_gold_q8: stock_yields.gold_q8,
        stock_faith_q8: stock_yields.faith_q8,
        stock_science_q8: stock_yields.science_q8,
        stock_culture_q8: stock_yields.culture_q8,
        happiness: inputs.happiness,
        wonder_modifiers: inputs.wonder_modifiers,
    }
}

fn city_food_inner<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    id: CityId,
    city: &City,
    context: CityYieldContext<'_, 'a>,
    snapshot: Option<&WorkedPlotYieldSnapshot>,
) -> i32 {
    let projected = WorkedPlotYieldSnapshot::default();
    let snapshot = snapshot.or_else(|| city.workforce.is_none().then_some(&projected));
    let standalone_policies = LazyCell::new(|| ActivePolicySources::new(rules, game, city.owner));
    let policies = context.policies.unwrap_or_else(|| &*standalone_policies);
    let context = CityYieldContext {
        policies: Some(policies),
        ..context
    };
    let compose = worked_plot_yields_with_sources(
        rules,
        game,
        id,
        city,
        context.improvements,
        context.policies,
    );
    let plot_yields = |plot| match snapshot {
        Some(snapshot) => snapshot.read_or_compose(plot, &compose),
        None => compose(plot),
    };
    let inputs = city_yield_inputs(
        rules,
        game,
        id,
        city,
        context,
        CityYieldScope::Food,
        &plot_yields,
    );
    inputs.food_from_workforce(rules, game, id, &plot_yields)
}

// Keep fixed yield sources in application order so that saturating addition has
// the same result when testing a candidate assignment and when crediting it.
struct CityYieldAdditions {
    values: Vec<Yields>,
    food_only: bool,
}

impl std::ops::AddAssign<Yields> for CityYieldAdditions {
    fn add_assign(&mut self, yields: Yields) {
        let relevant = if self.food_only {
            yields.food != 0
        } else {
            yields != Yields::ZERO
        };
        if relevant {
            self.values.push(yields);
        }
    }
}

fn stock_yield_with_percent(base_q8: i64, bonus_percent_q8: i64) -> i32 {
    const HUNDRED_PERCENT_Q8: i64 = 100 * 256;
    let base = i128::from(base_q8);
    let bonus = i128::from(bonus_percent_q8.max(-HUNDRED_PERCENT_Q8));
    (base + base * bonus / i128::from(HUNDRED_PERCENT_Q8))
        .clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32
}

pub(crate) fn stock_loyalty_yield_percent(city: &City) -> i32 {
    match city.loyalty_units() / City::LOYALTY_SCALE {
        ..=25 => -100,
        ..=50 => -50,
        ..=75 => -25,
        _ => 0,
    }
}

#[derive(Default)]
struct StockCityYields {
    gold_q8: i32,
    faith_q8: i32,
    science_q8: i32,
    culture_q8: i32,
}

#[derive(Clone, Copy)]
enum CityYieldScope {
    All,
    Food,
    CityBuild,
}

pub(crate) struct CityYieldInputs<'a> {
    pub(crate) initial: Yields,
    additions: CityYieldAdditions,
    percent: Yields,
    city_yield_percent: i32,
    loyalty_percent: i32,
    stock_loyalty_yield_percent: i32,
    difficulty_production_percent: i32,
    project_gold_q8: i64,
    project_faith_q8: i64,
    science_base_q8: i64,
    culture_base_q8: i64,
    difficulty_research_faith_percent: i32,
    happiness: HappinessLevel,
    happiness_yields: i32,
    wonder_modifiers: Adjustments,
    project: Option<&'a ProjectDef>,
    typed_production_percent: i32,
    stock_city_state_production: bool,
    owner: PlayerId,
}

impl<'a> CityYieldInputs<'a> {
    pub(crate) fn for_food(
        rules: &'a Ruleset,
        game: &Game,
        id: CityId,
        city: &City,
        plot_yields: &impl Fn(PlotId) -> Yields,
    ) -> Self {
        city_yield_inputs(
            rules,
            game,
            id,
            city,
            CityYieldContext::default(),
            CityYieldScope::Food,
            plot_yields,
        )
    }

    pub(crate) fn food_from_workforce(
        &self,
        rules: &Ruleset,
        game: &Game,
        city: CityId,
        plot_yields: &impl Fn(PlotId) -> Yields,
    ) -> i32 {
        let mut yields = self.initial;
        crate::city_economy::add_citizen_yields(rules, game, city, self, plot_yields, &mut yields);
        self.food_projection(rules, game, city)(yields.food, yields.production)
    }

    pub(crate) fn converts_production_to_food(&self) -> bool {
        self.project
            .is_some_and(|p| matches!(p.process, Some(ProjectProcess::Food)))
    }

    pub(crate) fn food_projection<'b>(
        &'b self,
        rules: &'b Ruleset,
        game: &'b Game,
        id: CityId,
    ) -> impl FnMut(i32, i32) -> i32 + 'b {
        let converts_production = self.converts_production_to_food();
        let mut converted_food = BTreeMap::new();
        move |food, production| {
            let food = self.fixed_food(food);
            if !converts_production {
                return food;
            }
            let converted = converted_food.entry(production).or_insert_with(|| {
                let (base, ..) = self.before_projects(
                    rules,
                    game,
                    id,
                    Yields {
                        production,
                        ..Yields::ZERO
                    },
                    CityYieldScope::Food,
                );
                production_yield(rules, game, id, base.production) / 2
            });
            food + *converted
        }
    }

    fn fixed_food(&self, food: i32) -> i32 {
        let food = self
            .additions
            .values
            .iter()
            .fold(food, |total, addition| total.saturating_add(addition.food));
        // Diplomacy and Happiness modify the other yields. Food gets the
        // city-specific, overall and Loyalty percentages in sequence.
        self.apply_loyalty(self.apply_city_percent(Yields {
            food: apply_percent(food, self.percent.food),
            ..Yields::ZERO
        }))
        .food
    }

    fn apply_city_percent(&self, yields: Yields) -> Yields {
        yields.scale_percent(self.city_yield_percent)
    }

    fn apply_loyalty(&self, yields: Yields) -> Yields {
        yields.scale_percent(self.loyalty_percent)
    }

    fn before_projects(
        &self,
        rules: &Ruleset,
        game: &Game,
        id: CityId,
        mut y: Yields,
        scope: CityYieldScope,
    ) -> (Yields, BuildProduction, StockCityYields) {
        for &addition in &self.additions.values {
            y += addition;
        }

        let include_stock_yields = !matches!(scope, CityYieldScope::Food);
        let city_build = matches!(scope, CityYieldScope::CityBuild);
        let unscaled_production = y.production;
        let unscaled_gold = y.gold;
        let unscaled_faith = y.faith;
        let unscaled_science = y.science;
        let unscaled_culture = y.culture;
        y = apply_yield_percent(y, self.percent);
        {
            // Keep diplomacy flat additions separate from the yields
            // entering the combined stock percentage.
            y.gold = 0;
            y.faith = 0;
            y.science = 0;
            y.culture = 0;
        }
        let base_production = y.production;
        let (y, diplomacy) = crate::diplomacy::modify_city_yields_for_build(rules, game, id, y);
        let envoy_production = diplomacy.envoy_production;
        let after_diplomacy = y.production;
        let stock_yields = if include_stock_yields {
            let diplomacy_percent = if city_build {
                Yields::ZERO
            } else {
                diplomacy.stock_research_percent
            };
            let common_percent = i64::from(self.city_yield_percent) - 100
                + i64::from(self.happiness_yields)
                + i64::from(self.stock_loyalty_yield_percent);
            let calculate = |base: i32, diplomacy: i32, base_q8, percent: i32, difficulty: i32| {
                let cents = i64::from(base) + i64::from(diplomacy);
                let base_q8 = crate::model::stock_q8_from_cents(cents).saturating_add(base_q8);
                let percent = i64::from(percent) + i64::from(difficulty) + common_percent;
                stock_yield_with_percent(base_q8, percent * 256)
            };
            StockCityYields {
                gold_q8: calculate(
                    unscaled_gold,
                    y.gold,
                    self.project_gold_q8,
                    self.percent.gold,
                    self.difficulty_production_percent,
                ),
                faith_q8: calculate(
                    unscaled_faith,
                    y.faith,
                    self.project_faith_q8,
                    self.percent.faith,
                    self.difficulty_research_faith_percent,
                ),
                science_q8: calculate(
                    unscaled_science,
                    y.science,
                    self.science_base_q8,
                    self.percent
                        .science
                        .saturating_add(diplomacy_percent.science),
                    self.difficulty_research_faith_percent,
                ),
                culture_q8: calculate(
                    unscaled_culture,
                    y.culture,
                    self.culture_base_q8,
                    self.percent
                        .culture
                        .saturating_add(diplomacy_percent.culture),
                    self.difficulty_research_faith_percent,
                ),
            }
        } else {
            StockCityYields::default()
        };
        let mut y = self.apply_city_percent(y);
        y.production = apply_percent(y.production, self.happiness_yields);
        y.gold = apply_percent(y.gold, self.happiness_yields);
        y.science = apply_percent(y.science, self.happiness_yields);
        y.culture = apply_percent(y.culture, self.happiness_yields);
        y.faith = apply_percent(y.faith, self.happiness_yields);
        let mut y = self.apply_loyalty(y);
        y.production = apply_percent(y.production, self.difficulty_production_percent);
        // Source definitions and flat yield providers still expose hundredths.
        // Convert that base once, then keep native work through each city-wide stage.
        let production = {
            let calculate = |flat: i32, typed_percent: i32| {
                let base =
                    ProductionWork::from_stock_source(unscaled_production.saturating_add(flat))
                        .raw_q8();
                let scale = |amount: i64, percent: i32| {
                    (i128::from(amount) * (100 + i128::from(percent)) / 100)
                        .clamp(i128::from(i64::MIN), i128::from(i64::MAX))
                        as i64
                };
                let modifier = self.percent.production.saturating_add(typed_percent);
                let (city_work, happiness_percent) = if self.stock_city_state_production {
                    // Happiness and the City-State penalty contribute to one
                    // signed adjustment, which truncates before adding to the base.
                    let base = i128::from(base);
                    let modifier = i128::from(modifier) + i128::from(self.happiness_yields);
                    ((base + base * modifier.max(-100) / 100) as i64, 0)
                } else {
                    (scale(base, modifier), self.happiness_yields)
                };
                let diplomacy = ProductionWork::from_stock_source(
                    after_diplomacy.saturating_sub(base_production),
                )
                .raw_q8();
                let raw = [
                    self.city_yield_percent - 100,
                    happiness_percent,
                    self.loyalty_percent - 100,
                    self.difficulty_production_percent,
                ]
                .into_iter()
                .fold(city_work.saturating_add(diplomacy), scale);
                ProductionWork::from_raw_q8(raw)
            };
            let generic = calculate(0, 0);
            let category = if envoy_production == 0 && self.typed_production_percent == 0 {
                generic
            } else {
                calculate(envoy_production, self.typed_production_percent)
            };
            y.production = category.hundredths();
            BuildProduction { category, generic }
        };
        if include_stock_yields {
            y.gold = crate::model::stock_q8_to_cents(stock_yields.gold_q8);
            y.faith = crate::model::stock_q8_to_cents(stock_yields.faith_q8);
            y.science = crate::model::stock_q8_to_cents(stock_yields.science_q8);
            y.culture = crate::model::stock_q8_to_cents(stock_yields.culture_q8);
        }
        (y, production, stock_yields)
    }

    fn finish(
        &self,
        rules: &Ruleset,
        game: &Game,
        id: CityId,
        y: Yields,
    ) -> (Yields, BuildProduction, StockCityYields) {
        let (mut y, mut build_production, mut stock_yields) =
            self.before_projects(rules, game, id, y, CityYieldScope::All);

        if let Some(project) = self.project {
            if let Some(process) = project.process {
                match process {
                    ProjectProcess::Food => {
                        y.food += production_yield(rules, game, id, y.production) / 2;
                    }
                    ProjectProcess::Faith => {
                        let amount = stock_production_work_rate(rules, game, id)
                            .apply(build_production.category)
                            .raw_q8()
                            / 2;
                        stock_yields.faith_q8 = i64::from(stock_yields.faith_q8)
                            .saturating_add(amount)
                            .clamp(i64::from(i32::MIN), i64::from(i32::MAX))
                            as i32;
                        y.faith = crate::model::stock_q8_to_cents(stock_yields.faith_q8);
                    }

                    ProjectProcess::Gold => {
                        let production = production_yield(rules, game, id, y.production);
                        {
                            let credit = crate::model::stock_q8_from_cents(i64::from(production));
                            stock_yields.gold_q8 = (i64::from(stock_yields.gold_q8) + credit)
                                .clamp(i64::from(i32::MIN), i64::from(i32::MAX))
                                as i32;
                            y.gold = crate::model::stock_q8_to_cents(stock_yields.gold_q8);
                        }
                    }
                }
                y.production = 0;
                build_production = BuildProduction::default();
            }
        }
        let final_yields = crate::civilization::complete::final_city_yields(rules, game, id, y);
        {
            let apply_conversion = |raw, before, after| {
                let conversion =
                    crate::model::stock_q8_from_cents(i64::from(after) - i64::from(before));
                (i64::from(raw) + conversion).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
            };
            stock_yields.science_q8 =
                apply_conversion(stock_yields.science_q8, y.science, final_yields.science);
            stock_yields.culture_q8 =
                apply_conversion(stock_yields.culture_q8, y.culture, final_yields.culture);
        }
        (
            game.players
                .get(self.owner)
                .map_or(final_yields, |p| p.generated_yields(final_yields)),
            build_production,
            stock_yields,
        )
    }
}
fn typed_city_production_percent(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    state: &City,
    policies: Option<&ActivePolicySources<'_>>,
) -> i32 {
    use crate::civilization::traits::{Trait, has};
    use crate::production::percent_q8;
    let Some(order) = &state.production else {
        return 0;
    };
    let Some(player) = game.players.get(state.owner) else {
        return 0;
    };
    let unit = matches!(order, Production::Unit(_));
    let mut raw = match order {
        Production::Unit(_)
        | Production::Building(_)
        | Production::Wonder { .. }
        | Production::District { .. }
        | Production::Repair(
            crate::tactics::RepairTarget::Building { .. } | crate::tactics::RepairTarget::Wonder(_),
        ) => crate::ordinary_content::kilwa_production_q8(rules, game, city, state.owner, unit),
        _ => 0,
    };
    if unit {
        if has(rules, player, Trait::SongsOfJeli) {
            raw += percent_q8(-30);
        }
        raw += percent_q8(i64::from(
            crate::ordinary_content::flower_power_production_percent(
                rules,
                game,
                state.owner,
                policies,
            ),
        ));
    }
    if matches!(order, Production::District { .. }) {
        raw += percent_q8(i64::from(crate::religion::production_bonus(
            rules, game, city, order,
        )));
        raw += percent_q8(i64::from(
            crate::civilization::complete::government_plaza_production_percent(
                rules, game, state, player, order,
            ),
        ));
    }
    ((raw * 100 + 128 * raw.signum()) / 256) as i32
}

fn city_yield_inputs<'a>(
    rules: &'a Ruleset,
    game: &Game,
    id: CityId,
    c: &City,
    query_context: CityYieldContext<'_, '_>,
    scope: CityYieldScope,
    plot_yields: &impl Fn(PlotId) -> Yields,
) -> CityYieldInputs<'a> {
    use crate::civilization::traits::{
        CityYieldTraits, city_yield_percent_by_type_with_traits, city_yield_percent_with_traits,
        city_yields_with_traits,
    };

    let owner_traits = CityYieldTraits::new(rules, game, id, c);
    let policies = query_context.policies;
    let yield_modifiers = CityYieldModifiers::new(rules, game, id, c, policies);
    let project = match &c.production {
        Some(Production::Project(key)) => rules.projects.get(*key),
        _ => None,
    };
    let all_yields = matches!(scope, CityYieldScope::All);
    let needs_production =
        all_yields || project.is_some_and(|p| p.process == Some(ProjectProcess::Food));
    let standalone_amenities = LazyCell::new(|| CityAmenities::new(rules, game, c.owner));
    let yield_amenities = query_context
        .amenities
        .unwrap_or_else(|| &*standalone_amenities);
    let mut initial = plot_yields(c.plot);
    if needs_production && crate::capital::has_operational_palace(game, id) {
        initial += Yields {
            production: 200,
            gold: 500,
            science: 200,
            culture: 100,
            ..Yields::ZERO
        };
    }
    let food_only = matches!(scope, CityYieldScope::Food) && !needs_production;
    let mut additions = CityYieldAdditions {
        values: Vec::new(),
        food_only,
    };

    let stock_yields = all_yields;
    let (project_gold_q8, project_faith_q8, mut science_base_q8, mut culture_base_q8) =
        if stock_yields {
            let stored = |yield_kind| {
                crate::production::district_projects::stored_conversion_q8(
                    &c.production_bank,
                    yield_kind,
                )
            };
            (
                stored(crate::rules::DistrictProjectYield::Gold),
                stored(crate::rules::DistrictProjectYield::Faith),
                stored(crate::rules::DistrictProjectYield::Science),
                stored(crate::rules::DistrictProjectYield::Culture),
            )
        } else {
            (0, 0, 0, 0)
        };
    if stock_yields {
        let population = i64::from(c.population);
        science_base_q8 = science_base_q8.saturating_add(population * 50 * 256 / 100);
        culture_base_q8 = culture_base_q8.saturating_add(population * 30 * 256 / 100);
    }
    for id in &c.districts {
        let Some(d) = game.districts.get(*id) else {
            continue;
        };
        let operational = crate::production::district_operational(d);
        let district = rules.districts.get(d.kind);
        if operational {
            if let Some(def) = district {
                additions += def.base_yields;
            }
            let mode = if food_only {
                DistrictAdjacencyMode::CurrentFood
            } else {
                DistrictAdjacencyMode::Current
            };
            additions += district_adjacency_with_modifiers(
                rules,
                game,
                DistrictAdjacencySite::Hosted(d, d.kind),
                mode,
                Some(&yield_modifiers),
                policies,
            );
        }
        let family = rules.district_base(d.kind);
        let building_percent = LazyCell::new(|| {
            crate::modifier::building_yield_percents(rules, game, d.city, family, policies)
        });
        for b in d.intact_buildings() {
            if let Some(def) = rules.buildings.get(b) {
                if operational && let Some(district) = district {
                    additions += district.building_bonus_yields;
                }
                // Building percentages only scale the matching base yield.
                if !all_yields
                    && def.yields.food == 0
                    && (!needs_production || def.yields.production == 0)
                {
                    continue;
                }
                let percent = *building_percent;
                let mut yields = apply_yield_percent(def.yields, percent);
                if stock_yields {
                    let raw = |base, modifier| {
                        i64::from(stock_yield_with_percent(
                            crate::model::stock_q8_from_cents(i64::from(base)),
                            i64::from(modifier) * 256,
                        ))
                    };
                    science_base_q8 =
                        science_base_q8.saturating_add(raw(def.yields.science, percent.science));
                    culture_base_q8 =
                        culture_base_q8.saturating_add(raw(def.yields.culture, percent.culture));
                    yields.science = 0;
                    yields.culture = 0;
                }
                additions += yields;
            }
        }
    }
    let wonder_channel = if needs_production {
        WonderChannel::All
    } else {
        WonderChannel::Yields
    };
    let wonder_modifiers = city_modifiers(rules, game, id, wonder_channel);
    additions += wonder_modifiers.add.yields;
    if !query_context
        .trade_routes
        .is_some_and(|routes| routes.add_yields(rules, game, id, &mut additions))
    {
        for (_, route) in game.trade_routes.iter() {
            if route.origin == id {
                additions += trade_route_yields(rules, game, route);
            }
        }
        additions += crate::trade::incoming_yields(rules, game, id);
    }
    if needs_production {
        // Flat suzerain abilities here grant Production, Culture, Science or Faith.
        additions += crate::diplomacy::citystate_extra_city_yields(rules, game, id);
    }
    additions += crate::religion::city_yields(rules, game, id);
    additions += crate::ordinary_content::city_yields_without_modifiers(rules, game, id, policies);
    if all_yields {
        additions += Yields {
            culture: crate::government::city_culture(rules, game, id),
            ..Yields::ZERO
        };
    }
    additions += crate::government::city_yields(rules, game, id);
    additions += owner_traits
        .as_ref()
        .map_or(Yields::ZERO, city_yields_with_traits);
    additions += crate::culture::city_yields(rules, game, id);
    additions += crate::environment::city_yield_adjustment_with_power(
        rules,
        game,
        id,
        c,
        yield_amenities.powered.power_lookup(),
    );
    let context = LazyCell::new(|| city_context(game, c));
    let mut percent = owner_traits
        .as_ref()
        .map_or(Yields::ZERO, city_yield_percent_by_type_with_traits)
        + crate::ordinary_content::city_yield_percent_without_wonder_modifiers(
            rules, game, id, policies,
        )
        + wonder_modifiers.percent.yields;
    if needs_production {
        percent.production += crate::government::city_production_percent(rules, game, id);
    }
    if all_yields {
        percent.gold += crate::government::abilities(rules, game, c.owner).map_or(0, |a| {
            if a.established_governor_gold_percent != 0
                && crate::diplomacy::established_governor(game, id).is_some()
            {
                a.established_governor_gold_percent
            } else {
                0
            }
        });
        percent.science += crate::culture::corporation_city_bonus(
            game,
            id,
            crate::culture::IndustryBonus::Science,
        );
        percent.culture += crate::culture::corporation_city_bonus(
            game,
            id,
            crate::culture::IndustryBonus::Culture,
        );
        percent.gold +=
            crate::culture::corporation_city_bonus(game, id, crate::culture::IndustryBonus::Gold);
        percent.faith +=
            crate::culture::corporation_city_bonus(game, id, crate::culture::IndustryBonus::Faith);
        percent.science += crate::diplomacy::citystate_science_percent(rules, game, id);
    }
    let mut modifier_amenities = 0;
    for m in &yield_modifiers.modifiers {
        if (!food_only
            || matches!(m.effect, Effect::FlatYields(y) | Effect::YieldPercent(y) if y.food != 0))
            && m.condition.matches(&context)
        {
            match m.effect {
                Effect::FlatYields(v) => additions += v,
                Effect::YieldPercent(v) => percent += v,
                Effect::Amenities(v) if needs_production => modifier_amenities += v,
                Effect::ProductionPercent(v)
                    if needs_production
                        && !matches!(
                            m.condition,
                            crate::modifier::Condition::UnitClass(_)
                                | crate::modifier::Condition::District(_)
                        ) =>
                {
                    percent.production += v
                }
                _ => {}
            }
        }
    }
    // Food uses Happiness only through Production converted by a process.
    let happiness = if needs_production {
        let amenities = city_amenities_with_luxuries(
            rules,
            game,
            id,
            c,
            yield_amenities,
            query_context.luxuries,
            policies,
            |powered, inputs| {
                non_luxury_amenities_with_modifiers(
                    rules,
                    game,
                    id,
                    c,
                    powered,
                    CityAmenityModifiers {
                        wonders: wonder_modifiers,
                        modifier_amenities,
                        inputs,
                        policies,
                    },
                )
            },
        );
        HappinessLevel::from_amenities(amenities)
    } else {
        HappinessLevel::Content
    };
    let happiness_yields = happiness.non_food_yield_percent();
    let happiness_yields = if happiness_yields > 0 {
        apply_percent(
            happiness_yields,
            crate::culture::empire_bonus(
                game,
                c.owner,
                crate::culture::EmpireBonusKind::HappinessYields,
            ),
        )
    } else {
        happiness_yields
    };
    let difficulty = if needs_production {
        crate::setup::game_difficulty::modifiers(game, c.owner)
    } else {
        crate::setup::game_difficulty::Modifiers::default()
    };
    CityYieldInputs {
        initial,
        additions,
        percent,
        city_yield_percent: 100
            + owner_traits
                .as_ref()
                .map_or(0, city_yield_percent_with_traits),
        loyalty_percent: 100 + crate::diplomacy::loyalty_yield_percent(game, id),
        stock_loyalty_yield_percent: if stock_yields {
            stock_loyalty_yield_percent(c)
        } else {
            0
        },
        difficulty_production_percent: difficulty.production_gold,
        difficulty_research_faith_percent: if stock_yields {
            difficulty.science_culture_faith
        } else {
            0
        },
        project_gold_q8,
        project_faith_q8,
        science_base_q8,
        culture_base_q8,
        happiness,
        happiness_yields,
        wonder_modifiers,
        project,
        typed_production_percent: if stock_yields {
            typed_city_production_percent(rules, game, id, c, policies)
        } else {
            0
        },
        stock_city_state_production: needs_production
            && game
                .players
                .get(c.owner)
                .is_some_and(|owner| city_state_production::profile(rules, owner).is_some()),
        owner: c.owner,
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct UnitStats {
    pub melee: i32,
    pub ranged: i32,
    pub bombard: i32,
    pub movement: crate::MovementPoints,
    pub range: u32,
    pub sight: u32,
}
pub fn unit_stats(rules: &Ruleset, game: &Game, id: UnitId) -> Option<UnitStats> {
    let mut own = unescorted_unit_stats(rules, game, id)?;
    own.movement =
        crate::tactics::escort_movement_allowance(rules, game, id, own.movement, |member| {
            unescorted_unit_stats(rules, game, member)
                .map_or(crate::MovementPoints::ZERO, |other| other.movement)
        });
    Some(own)
}

/// Effective sight without computing movement, combat strength, or escort effects.
pub(crate) fn unit_sight_range(rules: &Ruleset, game: &Game, id: UnitId) -> Option<u32> {
    let unit = game.units.get(id)?;
    let definition = rules.units.get(unit.kind);
    unit_sight_range_with_carriers(rules, game, id, unit, definition, None)
}

pub(crate) fn unit_sight_range_with_carriers(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    definition: Option<&UnitDef>,
    carrier_ranges: Option<&BTreeMap<UnitId, u32>>,
) -> Option<u32> {
    let definition = definition?;
    let player = game.players.get(unit.owner)?;
    let civilization_sight = civilization::complete::CivilizationSight::new(rules, player);
    Some(effective_sight_with_civilization_bonus(
        rules,
        game,
        id,
        unit,
        definition,
        carrier_ranges,
        civilization_sight.bonus(unit, unit.embarked),
    ))
}

pub(crate) fn unit_sight_range_with_embarkation(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    definition: Option<&UnitDef>,
    embarked: bool,
) -> Option<u32> {
    if unit.embarked == embarked {
        return unit_sight_range_with_carriers(rules, game, id, unit, definition, None);
    }
    let definition = definition?;
    let player = game.players.get(unit.owner)?;
    let civilization_sight = civilization::complete::CivilizationSight::new(rules, player);
    // Only land units change embarkation, so carrier sight is irrelevant here.
    Some(intrinsic_sight(
        game,
        id,
        unit,
        definition,
        civilization_sight.bonus(unit, embarked),
    ))
}

fn effective_sight(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    definition: &UnitDef,
    carrier_ranges: Option<&BTreeMap<UnitId, u32>>,
) -> u32 {
    effective_sight_with_civilization_bonus(
        rules,
        game,
        id,
        unit,
        definition,
        carrier_ranges,
        civilization::complete::sight_bonus_for(rules, game, unit, unit.embarked),
    )
}

pub(crate) fn effective_sight_with_civilization_bonus(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    definition: &UnitDef,
    carrier_ranges: Option<&BTreeMap<UnitId, u32>>,
    civilization_bonus: u32,
) -> u32 {
    let own = intrinsic_sight(game, id, unit, definition, civilization_bonus);
    if definition.class != UnitClass::NavalCarrier {
        return own;
    }
    let onboard = match carrier_ranges {
        Some(ranges) => ranges.get(&id).copied(),
        None => onboard_sight(rules, game, Some(id))
            .map(|(_, range)| range)
            .max(),
    };
    onboard.map_or(own, |range| own.max(range))
}

fn intrinsic_sight(
    game: &Game,
    id: UnitId,
    unit: &Unit,
    definition: &UnitDef,
    civilization_bonus: u32,
) -> u32 {
    definition.sight
        + civilization_bonus
        + crate::tactics::sight_bonus(game, id)
        + if definition.domain == Domain::Sea {
            crate::culture::empire_bonus(
                game,
                unit.owner,
                crate::culture::EmpireBonusKind::NavalSight,
            )
            .max(0) as u32
        } else {
            0
        }
}

/// Aggregate the highest currently onboard sight for each carrier in one pass.
pub(crate) fn carrier_sight_ranges(rules: &Ruleset, game: &Game) -> BTreeMap<UnitId, u32> {
    let mut ranges = BTreeMap::<UnitId, u32>::new();
    for (carrier, range) in onboard_sight(rules, game, None) {
        let highest = ranges.entry(carrier).or_default();
        *highest = (*highest).max(range);
    }
    ranges
}

fn onboard_sight<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    only_carrier: Option<UnitId>,
) -> impl Iterator<Item = (UnitId, u32)> + 'a {
    game.systems
        .air
        .aircraft
        .iter()
        .filter_map(move |(&id, aircraft)| {
            let crate::air::Base::Carrier(carrier) = aircraft.base else {
                return None;
            };
            if only_carrier.is_some_and(|selected| selected != carrier) || aircraft.patrol.is_some()
            {
                return None;
            }
            let unit = game.units.get(id)?;
            let ship = game.units.get(carrier)?;
            let definition = rules.units.get(unit.kind)?;
            (unit.hp > 0
                && ship.hp > 0
                && unit.owner == ship.owner
                && definition.domain == Domain::Air)
                .then(|| {
                    let civilization_bonus =
                        civilization::complete::sight_bonus_for(rules, game, unit, unit.embarked);
                    (
                        carrier,
                        intrinsic_sight(game, id, unit, definition, civilization_bonus),
                    )
                })
        })
}

/// Live movement available to an ordinary move. Stock formations project their
/// pace from the individual members' remaining movement.
pub(crate) fn remaining_movement(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
) -> crate::MovementPoints {
    let Some(unit) = game.units.get(id) else {
        return crate::MovementPoints::ZERO;
    };
    if let Some(group) = crate::tactics::active_escort(rules, game, id) {
        return group.movement_allowance(rules, game, |member| {
            let unit = game.units.get(member).unwrap();
            effective_personal_movement(rules, game, member, unit, unit.movement)
        });
    }
    effective_personal_movement(rules, game, id, unit, unit.movement)
}

fn effective_personal_movement(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    movement: crate::MovementPoints,
) -> crate::MovementPoints {
    if attack_ended_movement(rules, game, id, unit) {
        crate::MovementPoints::ZERO
    } else {
        movement
    }
}

fn attack_ended_movement(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> bool {
    let stock_military = rules.units.get(unit.kind).is_some_and(|definition| {
        definition.domain != Domain::Air
            && !definition.attack_modes.is_empty()
            && !matches!(
                definition.class,
                UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
            )
    });
    let attacked = if stock_military {
        unit.attacks_remaining < crate::tactics::attacks_per_turn(game, id)
    } else {
        unit.activity == crate::model::UnitActivity::Attacked
    };
    attacked && !crate::tactics::moves_after_attacking(game, id)
}

/// Capture only the participants affected by a formation-changing operation.
pub(crate) fn escort_allowances(
    _rules: &Ruleset,
    _game: &Game,
    _id: UnitId,
) -> Vec<(UnitId, crate::MovementPoints)> {
    {
        return Vec::new();
    }
}

/// Preserve movement already spent and historical activation allowances. Empty
/// budgets stay empty, so toggling a formation cannot revive an exhausted unit.
pub(crate) fn reconcile_escort_allowances(
    rules: &Ruleset,
    game: &mut Game,
    previous: Vec<(UnitId, crate::MovementPoints)>,
) {
    for (id, before) in previous {
        let Some(after) = unit_stats(rules, game, id).map(|s| s.movement) else {
            continue;
        };
        let adjust = |value: crate::MovementPoints| {
            crate::MovementPoints::from_quarters(if after >= before {
                value
                    .quarters()
                    .saturating_add(after.quarters() - before.quarters())
            } else {
                value
                    .quarters()
                    .saturating_sub(before.quarters() - after.quarters())
            })
        };
        let unit = game.units.get_mut(id).unwrap();
        if !unit.movement.is_empty() {
            unit.movement = adjust(unit.movement);
        }
        unit.movement_start = Some(adjust(unit.movement_start.unwrap_or(before)));
    }
}

pub(crate) fn unescorted_unit_stats(rules: &Ruleset, game: &Game, id: UnitId) -> Option<UnitStats> {
    unescorted_stats(rules, game, id, false)
}

/// Defensive melee strength before wounds and other combat modifiers.
pub(crate) fn unit_base_melee_defense(game: &Game, unit: &Unit, definition: &UnitDef) -> i32 {
    let embarked_era = if unit.embarked {
        game.players.get(unit.owner).map(|owner| owner.era)
    } else {
        None
    };
    unit_base_melee_defense_for_state(game, &unit.kind, unit.owner, definition, embarked_era)
}

pub(crate) fn unit_base_melee_defense_for_state(
    game: &Game,
    kind: &UnitKind,
    owner: PlayerId,
    definition: &UnitDef,
    embarked_era: Option<Era>,
) -> i32 {
    if let Some(era) = embarked_era
        && !definition.can_fight_while_embarked
        && !matches!(
            definition.formation_class(),
            FormationClass::Civilian | FormationClass::Support
        )
    {
        let base = match era {
            Era::Ancient => 10,
            Era::Classical | Era::Medieval => 15,
            Era::Renaissance => 30,
            Era::Industrial => 35,
            Era::Modern => 50,
            Era::Atomic | Era::Information | Era::Future => 55,
        };
        return if *kind == UnitKind::Nihang {
            base + crate::diplomacy::stock_nihang_training_bonus(game, owner)
        } else {
            base
        };
    }
    // Religious definitions store theological strength in the melee field.
    if definition.class == UnitClass::Religious {
        return 0;
    }
    crate::diplomacy::live_unit_melee(game, *kind, owner, definition.melee)
}

pub(crate) fn unit_defensive_strength(rules: &Ruleset, game: &Game, id: UnitId) -> Option<i32> {
    unescorted_stats(rules, game, id, true).map(|stats| stats.melee)
}

pub(crate) fn unit_injury_penalty(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> i32 {
    if crate::tactics::ignores_wounded_penalty(game, id) {
        return 0;
    }
    let wound_reduction = injury_reduction_percent(rules, game, unit.owner);
    apply_percent((100 - unit.hp).max(0) / 10, -wound_reduction.clamp(0, 100))
}

pub(crate) fn injury_reduction_percent(rules: &Ruleset, game: &Game, owner: PlayerId) -> i32 {
    crate::ordinary_content::active_policy_effects(rules, game, owner)
        .filter_map(|effect| match effect {
            crate::ordinary_content::PolicyEffect::InjuryPenaltyReduction(percent) => Some(percent),
            _ => None,
        })
        .sum()
}

fn personal_movement_on_surface(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    (plot, tile, emergency_bonus): (PlotId, &Plot, i32),
    embarked: bool,
) -> Option<crate::MovementPoints> {
    let unit = &Unit {
        plot,
        embarked,
        ..unit.clone()
    };
    let definition = rules.units.get(unit.kind)?;
    let owner = game.players.get(unit.owner)?;
    let mut movement = base_unit_movement(rules, game, owner, unit, definition);
    for effect in unit_modifier_effects(rules, game, unit, definition.class) {
        if let Effect::Movement(amount) = effect {
            movement += amount;
        }
    }
    let (_, aura) = crate::culture::military_aura(rules, game, id);
    let (_, retired, _) = crate::culture::unit_retirement_bonuses(rules, game, id);
    let bonuses = FixedMovementBonuses::new(rules, game, id, unit, (aura, retired));
    Some(bonuses.apply(
        rules,
        game,
        unit,
        definition,
        movement,
        (Some(tile), emergency_bonus),
    ))
}

pub(crate) fn stock_embarked_base(game: &Game, actor: PlayerId, owner: &Player) -> i32 {
    let lighthouse = game
        .world
        .operational_wonder(WonderKind::GreatLighthouse)
        .and_then(|city| game.cities.get(city))
        .is_some_and(|city| city.owner == actor);
    let dedication = crate::environment::golden_dedication(
        game,
        actor,
        crate::environment::Dedication::HicSuntDracones,
    );
    2 + [
        (TechnologyId::SquareRigging, 1),
        (TechnologyId::SteamPower, 2),
        (TechnologyId::Combustion, 1),
    ]
    .into_iter()
    .filter_map(|(technology, bonus)| owner.technologies.contains(&technology).then_some(bonus))
    .sum::<i32>()
        + i32::from(lighthouse)
        + 2 * i32::from(dedication)
}

pub(crate) fn stock_route_base_movement(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
) -> Option<[crate::MovementPoints; 2]> {
    let unit = game.units.get(id)?;
    let definition = rules.units.get(unit.kind)?;
    let base = crate::MovementPoints::from_whole(definition.movement);
    let zero = crate::MovementPoints::ZERO;
    match definition.domain {
        Domain::Land => {
            let sea = if !movement_capabilities(rules, game, id)?.can_embark {
                zero
            } else if definition.can_fight_while_embarked {
                base
            } else {
                let owner = game.players.get(unit.owner)?;
                crate::MovementPoints::from_whole(stock_embarked_base(game, unit.owner, owner))
            };
            Some([base, sea])
        }
        Domain::Sea => Some([zero, base]),
        _ => None,
    }
}

fn base_unit_movement(
    _rules: &Ruleset,
    game: &Game,
    owner: &Player,
    unit: &Unit,
    definition: &UnitDef,
) -> i32 {
    if unit.embarked && definition.domain == Domain::Land && !definition.can_fight_while_embarked {
        stock_embarked_base(game, unit.owner, owner)
    } else {
        definition.movement
    }
}

pub(crate) fn unplaced_movement_allowance(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &UnplacedUnit,
) -> crate::MovementPoints {
    let Some(definition) = rules.units.get(unit.kind) else {
        return crate::MovementPoints::ZERO;
    };
    let owner = unit.owner;
    let kind = unit.kind;
    let modifier_movement = unit_modifier_effects_for(rules, game, owner, definition.class, None)
        .filter_map(|effect| match *effect {
            Effect::Movement(amount) => Some(amount),
            _ => None,
        })
        .sum::<i32>();
    let promotions = unit
        .promotion_progress()
        .map(|progress| &progress.promotions);
    let movement = definition.movement
        + modifier_movement
        + unit.training_movement_bonus()
        + crate::modifier::unit_movement_modifier_for(rules, game, owner, kind, definition)
        + crate::tactics::intrinsic_movement_bonus(game, owner, Some(definition), promotions)
        + crate::civilization::complete::owner_movement_bonus(game, owner)
        + crate::environment::unit_movement_bonus(game, owner, kind)
        + crate::environment::naval_movement_dedication(
            game,
            owner,
            definition.domain == Domain::Sea,
        )
        + crate::diplomacy::levied_movement_bonus(game, id);
    crate::MovementPoints::from_whole(movement.max(1))
}

/// These bonuses use the unit's own abilities and the immutable game state.
#[derive(Clone, Copy)]
struct FixedMovementBonuses {
    training: i32,
    aura: i32,
    levied: i32,
    retired: i32,
    geography: i32,
    tactics: i32,
    environment: i32,
    rock_band: i32,
    ordinary: i32,
}

impl FixedMovementBonuses {
    fn new(
        rules: &Ruleset,
        game: &Game,
        id: UnitId,
        unit: &Unit,
        (aura, retired): (i32, i32),
    ) -> Self {
        Self {
            training: unit.training_movement_bonus(),
            aura,
            levied: crate::diplomacy::levied_movement_bonus(game, id),
            retired,
            geography: crate::geography::movement_bonus(game, id),
            tactics: crate::tactics::movement_bonus(rules, game, id),
            environment: crate::environment::unit_movement_bonus(game, unit.owner, unit.kind),
            rock_band: crate::rock_bands::movement_bonus(game, id),
            ordinary: crate::ordinary_content::unit_movement_bonus(rules, game, id),
        }
    }

    fn apply(
        self,
        rules: &Ruleset,
        game: &Game,
        unit: &Unit,
        definition: &UnitDef,
        movement: i32,
        (tile, emergency_bonus): (Option<&Plot>, i32),
    ) -> crate::MovementPoints {
        let naval_bonus = if unit.embarked && definition.domain == Domain::Land {
            0
        } else {
            crate::environment::naval_movement_bonus_for(rules, game, unit)
        };
        let bonuses = self.training
            + self.aura
            + self.levied
            + self.retired
            + crate::civilization::complete::movement_bonus_for(rules, game, unit, tile)
            + self.geography
            + naval_bonus
            + self.tactics
            + self.environment
            + self.rock_band
            + crate::religion::movement_bonus(rules, game, unit)
            + self.ordinary
            + emergency_bonus;
        crate::MovementPoints::from_whole((movement + bonuses).max(1))
    }
}

fn unescorted_stats(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    defending: bool,
) -> Option<UnitStats> {
    let unit = game.units.get(id)?;
    let d = rules.units.get(unit.kind)?;
    let owner = game.players.get(unit.owner)?;
    let melee = if defending {
        unit_base_melee_defense(game, unit, d)
    } else {
        crate::diplomacy::live_unit_melee(game, unit.kind, unit.owner, d.melee)
    };
    let wounded = unit_injury_penalty(rules, game, id, unit);
    let (aura_strength, aura_movement) = crate::culture::military_aura(rules, game, id);
    let (retired_strength, retired_movement, _) =
        crate::culture::unit_retirement_bonuses(rules, game, id);
    let (siege_range, siege_strength) = if d.class == UnitClass::Siege {
        crate::unit_auras::siege_bonuses(rules, game, id)
    } else {
        (0, 0)
    };
    let mut strength = crate::government::unit_combat_strength(rules, game, id)
        + aura_strength
        + crate::unit_economy::shortage_strength(rules, game, id)
        + retired_strength
        + crate::tactics::formation_strength(rules, game, id)
        + crate::diplomacy::levied_strength_bonus(game, id)
        + crate::congress::combat_modifier(game, d.class);
    let mut movement = base_unit_movement(rules, game, owner, unit, d);
    for effect in unit_modifier_effects(rules, game, unit, d.class) {
        match *effect {
            Effect::CombatStrength(v) => strength += v,
            Effect::Movement(v) => movement += v,
            _ => {}
        }
    }
    let movement =
        FixedMovementBonuses::new(rules, game, id, unit, (aura_movement, retired_movement)).apply(
            rules,
            game,
            unit,
            d,
            movement,
            (
                game.board.get(unit.plot),
                crate::congress::emergency_movement_bonus(game, unit.owner, unit.plot),
            ),
        );
    let policy_range = if d.ranged > 0 || d.bombard > 0 {
        crate::ordinary_content::active_policy_effects(rules, game, unit.owner)
            .filter_map(|effect| {
                if let crate::ordinary_content::PolicyEffect::CombatRange(range) = effect {
                    Some(range)
                } else {
                    None
                }
            })
            .sum::<i32>()
            .max(0) as u32
    } else {
        0
    };
    let effective_strength = |base: i32| {
        if base > 0 {
            (base - wounded + strength)
                .saturating_add(siege_strength)
                .max(0)
        } else {
            0
        }
    };
    Some(UnitStats {
        melee: effective_strength(melee),
        ranged: effective_strength(d.ranged),
        bombard: effective_strength(d.bombard),
        movement,
        range: (d.range + policy_range + crate::tactics::range_bonus(rules, game, id))
            .saturating_add(siege_range),
        sight: effective_sight(rules, game, id, unit, d, None),
    })
}
/// Own-unit capabilities, independent of destination knowledge or occupancy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MovementCapabilities {
    pub domain: Domain,
    pub can_embark: bool,
    pub can_enter_ocean: bool,
    /// Owned Terracotta permission, restricted to Archaeologists.
    #[serde(default)]
    pub archaeologist_borders: bool,
}

/// Reads the unit's definition, applicable technologies and earned abilities.
pub fn movement_capabilities(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
) -> Option<MovementCapabilities> {
    let unit = game.units.get(id)?;
    let access = unit.kind == UnitKind::Archaeologist
        && crate::ordinary_content::archaeologist_open_borders(rules, game, unit.owner);
    let definition = rules.units.get(unit.kind)?;
    movement_capabilities_for_unit(rules, game, Some(id), unit, definition, access)
}

pub(crate) fn movement_capabilities_for_unit(
    rules: &Ruleset,
    game: &Game,
    id: Option<UnitId>,
    unit: &Unit,
    definition: &UnitDef,
    access: bool,
) -> Option<MovementCapabilities> {
    let player = game.players.get(unit.owner)?;
    if definition.domain == Domain::Land
        && crate::tactics::capturable_civilian_kind(rules, unit.kind)
    {
        let previous_owner =
            id.and_then(|id| game.systems.tactics.civilian_origins.get(&id).copied());
        return Some(stock_civilian_movement_capabilities(
            rules,
            game,
            unit.owner,
            previous_owner,
            unit.kind,
        ));
    }
    Some(MovementCapabilities {
        domain: definition.domain,
        archaeologist_borders: unit.kind == UnitKind::Archaeologist && access,
        can_embark: definition.domain == Domain::Land
            && (player.technologies.contains(&TechnologyId::Shipbuilding)
                || crate::civilization::complete::can_embark_for_player(
                    rules,
                    player,
                    definition.can_trade,
                )),
        can_enter_ocean: player.technologies.contains(&TechnologyId::Cartography)
            || crate::civilization::complete::can_enter_ocean_for_player(rules, player)
            || definition.domain == Domain::Sea
                && crate::culture::empire_bonus(
                    game,
                    unit.owner,
                    crate::culture::EmpireBonusKind::NavalOcean,
                ) != 0,
    })
}

pub(crate) fn stock_civilian_movement_capabilities(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    previous_owner: Option<PlayerId>,
    kind: UnitKind,
) -> MovementCapabilities {
    use crate::civilization::traits::{Trait, trait_check};

    let player = game.players.get(owner).expect("civilian owner exists");
    let has = trait_check(rules, player);
    let mana = has(Trait::Mana);
    let embark_technology = |player: &Player| {
        player.technologies.contains(&TechnologyId::Shipbuilding)
            || kind == UnitKind::Builder && player.technologies.contains(&TechnologyId::Sailing)
    };
    let previous = previous_owner
        .filter(|&previous| previous != owner)
        .and_then(|previous| game.players.get(previous));
    MovementCapabilities {
        domain: Domain::Land,
        can_embark: mana || embark_technology(player) || previous.is_some_and(embark_technology),
        can_enter_ocean: player.technologies.contains(&TechnologyId::Cartography)
            || mana
            || has(Trait::Knarr) && player.technologies.contains(&TechnologyId::Shipbuilding),
        archaeologist_borders: false,
    }
}

/// Terrain/domain eligibility shared by truth-state validation and observed navigation.
/// Borders, occupants, natural wonders and stale or unknown knowledge need separate checks.
pub fn terrain_entry_allowed(capabilities: &MovementCapabilities, plot: &Plot) -> bool {
    terrain_entry_allowed_with_passage(capabilities, plot, false)
}

pub fn terrain_entry_allowed_with_passage(
    capabilities: &MovementCapabilities,
    plot: &Plot,
    passage: bool,
) -> bool {
    if plot.terrain == Terrain::Mountain {
        return false;
    }
    match capabilities.domain {
        Domain::Sea => {
            plot.feature != Some(Feature::Ice)
                && (is_water(plot) || plot.city.is_some() || passage)
                && (plot.terrain != Terrain::Ocean || capabilities.can_enter_ocean)
        }
        Domain::Land if is_water(plot) => {
            is_navigable_water(plot)
                && capabilities.can_embark
                && (plot.terrain != Terrain::Ocean || capabilities.can_enter_ocean)
        }
        _ => true,
    }
}

pub(crate) fn terrain_entry_allowed_with_naval_access(
    _rules: &Ruleset,
    capabilities: &MovementCapabilities,
    plot: &Plot,
    naval_access: bool,
) -> bool {
    if capabilities.domain == Domain::Sea && !is_water(plot) {
        return naval_access
            && plot.terrain != Terrain::Mountain
            && plot.feature != Some(Feature::Ice);
    }
    terrain_entry_allowed_with_passage(capabilities, plot, naval_access)
}

pub(crate) fn step_terrain_entry_allowed(
    capabilities: &MovementCapabilities,
    plot: &Plot,
    passage: bool,
    bridge: crate::bridges::Step,
    embarked: bool,
) -> bool {
    if capabilities.domain == Domain::Land {
        if !is_water(plot) && !bridge.dry_exit_allowed(capabilities.can_embark, embarked) {
            return false;
        }
        if bridge.directional_connection(embarked) {
            return true;
        }
        if bridge.water_approach_to_stock() {
            return is_navigable_water(plot);
        }
    }
    terrain_entry_allowed_with_passage(capabilities, plot, passage)
}

/// Class grouping independent of domain and embarkation. Gameplay placement
/// also accounts for the unit's domain and destination embarkation state.
pub fn stacking_layer(class: UnitClass) -> u8 {
    match class {
        UnitClass::Support => 3,
        UnitClass::Religious => 2,
        UnitClass::Civilian => 1,
        _ => 0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OccupancyLayer {
    LandCombat,
    EmbarkedCombat,
    NavalCombat,
    Air,
    Trader,
    Civilian,
    Religious,
    Support,
}

impl OccupancyLayer {
    pub(crate) fn new(domain: Domain, class: UnitClass, embarked: bool) -> Self {
        match (domain, class, embarked) {
            (Domain::Air, _, _) => Self::Air,
            (_, UnitClass::Civilian, _) => Self::Civilian,
            (_, UnitClass::Religious, _) => Self::Religious,
            (_, UnitClass::Support, _) => Self::Support,
            (Domain::Sea, _, _) => Self::NavalCombat,
            (Domain::Land, _, true) => Self::EmbarkedCombat,
            (Domain::Land, _, false) => Self::LandCombat,
        }
    }

    pub(crate) fn for_unit(rules: &Ruleset, kind: UnitKind, embarked: bool) -> Option<Self> {
        let definition = rules.units.get(kind)?;
        Some(Self::for_definition(kind, definition, embarked))
    }

    fn for_unit_kind(rules: &Ruleset, kind: &UnitKind, embarked: bool) -> Option<Self> {
        let definition = rules.units.get(*kind)?;
        Some(Self::for_definition(*kind, definition, embarked))
    }

    fn for_definition(kind: UnitKind, definition: &UnitDef, embarked: bool) -> Self {
        if crate::trade::is_trader(kind) {
            Self::Trader
        } else {
            Self::new(definition.domain, definition.class, embarked)
        }
    }

    fn shares_tile_as_trader(self, other: Option<Self>) -> bool {
        self == Self::Trader || other == Some(Self::Trader)
    }

    pub(crate) fn is_surface_combat(self) -> bool {
        matches!(
            self,
            Self::LandCombat | Self::EmbarkedCombat | Self::NavalCombat
        )
    }
}

/// Class-only stacking check. This treats all military classes alike when
/// callers lack domain and embarkation state.
pub fn entry_blocks(
    mover_class: UnitClass,
    other_class: Option<UnitClass>,
    same_owner: bool,
    active_trader: bool,
    covert: bool,
) -> bool {
    let class_layer = |class| OccupancyLayer::new(Domain::Land, class, false);
    let mover = class_layer(mover_class);
    let other = if active_trader && mover.is_surface_combat() {
        Some(OccupancyLayer::Trader)
    } else {
        other_class.map(class_layer)
    };
    occupancy_blocks(mover, other, same_owner, covert)
}

pub(crate) fn occupancy_blocks(
    mover: OccupancyLayer,
    other: Option<OccupancyLayer>,
    same_owner: bool,
    covert: bool,
) -> bool {
    !covert && !mover.shares_tile_as_trader(other) && (!same_owner || other == Some(mover))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Landing {
    Open,
    PassThrough,
    StopOnly,
    Blocked,
}

impl Landing {
    pub(crate) fn can_stop(self) -> bool {
        matches!(self, Self::Open | Self::StopOnly)
    }

    pub(crate) fn combine(self, other: Self) -> Self {
        match (self, other) {
            (Self::Blocked, _)
            | (_, Self::Blocked)
            | (Self::PassThrough, Self::StopOnly)
            | (Self::StopOnly, Self::PassThrough) => Self::Blocked,
            (Self::PassThrough, _) | (_, Self::PassThrough) => Self::PassThrough,
            (Self::StopOnly, _) | (_, Self::StopOnly) => Self::StopOnly,
            _ => Self::Open,
        }
    }
}

fn occupancy_landing(
    mover: OccupancyLayer,
    other: Option<OccupancyLayer>,
    friendly: bool,
    hostile: bool,
    hostile_entry: bool,
    covert: bool,
) -> Landing {
    // Sharing the religious layer leaves any Condemn Heretic action to the player.
    let shares_religious_tile = mover.is_surface_combat()
        && other == Some(OccupancyLayer::Religious)
        || mover == OccupancyLayer::Religious
            && other.is_some_and(OccupancyLayer::is_surface_combat);
    if covert || mover.shares_tile_as_trader(other) || shares_religious_tile {
        return Landing::Open;
    }
    if hostile_entry {
        return Landing::StopOnly;
    }
    match (occupancy_blocks(mover, other, friendly, covert), hostile) {
        (true, true) => Landing::Blocked,
        (true, false) => Landing::PassThrough,
        (false, true) => Landing::StopOnly,
        (false, false) => Landing::Open,
    }
}

/// Standalone Great People occupy the civilian slot. Linked Prophets already
/// appear in the unit store and must not be projected a second time.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct GreatPersonOccupant {
    pub owner: PlayerId,
    pub plot: PlotId,
    pub land_surface: bool,
}

impl GreatPersonOccupant {
    pub(crate) fn blocks(
        self,
        mover: OccupancyLayer,
        actor: PlayerId,
        surface: Option<bool>,
    ) -> bool {
        surface.is_none_or(|land| land == self.land_surface)
            && occupancy_blocks(
                mover,
                Some(OccupancyLayer::Civilian),
                self.owner == actor,
                false,
            )
    }

    fn landing(
        self,
        mover: OccupancyLayer,
        definition: &UnitDef,
        actor: PlayerId,
        surface: Option<bool>,
        hostile: bool,
    ) -> Landing {
        if surface.is_some_and(|land| land != self.land_surface) {
            return Landing::Open;
        }
        let hostile_entry = hostile
            && matches!(
                mover,
                OccupancyLayer::LandCombat | OccupancyLayer::NavalCombat
            )
            && definition.melee > 0;
        occupancy_landing(
            mover,
            Some(OccupancyLayer::Civilian),
            self.owner == actor,
            hostile,
            hostile_entry,
            false,
        )
    }
}

pub(crate) fn great_person_occupants(
    game: &Game,
    mut includes: impl FnMut(PlotId) -> bool,
) -> impl Iterator<Item = GreatPersonOccupant> {
    game.systems
        .culture
        .people
        .iter()
        .filter_map(move |person| {
            let crate::culture::PersonLocation::OnMap { plot, embarked, .. } = person.location
            else {
                return None;
            };
            (person.charges > 0 && includes(plot)).then(|| GreatPersonOccupant {
                owner: person.owner,
                plot,
                land_surface: !embarked && !crate::culture::person_is_admiral(person),
            })
        })
}

pub(crate) fn great_person_slot_blocks_unit(
    rules: &Ruleset,
    kind: UnitKind,
    embarked: bool,
    same_owner: bool,
    surface: Option<bool>,
) -> bool {
    surface.is_none_or(|land| land == crate::bridges::deck_unit(rules, kind, embarked))
        && occupancy_blocks(
            OccupancyLayer::Civilian,
            OccupancyLayer::for_unit(rules, kind, embarked),
            same_owner,
            kind == UnitKind::Spy,
        )
}

pub fn can_enter(rules: &Ruleset, game: &Game, id: UnitId, to: PlotId) -> bool {
    matches!(assess_entry(rules, game, id, to), Entry::Known(landing) if landing.can_stop())
}

#[derive(PartialEq, Eq)]
enum Entry {
    Known(Landing),
    HiddenBlock,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum EntryKnowledge {
    #[default]
    Truth,
    ClassifyHidden,
    Disclosed,
}

#[derive(Clone, Copy, Default)]
struct EntryOptions<'a> {
    knowledge: EntryKnowledge,
    formation_capture: bool,
    attack_placement: bool,
    excluded: &'a [UnitId],
}

/// Classify blockers against the same facts used to resolve the step. A known
/// obstruction takes precedence even if there is also a hidden obstruction.
fn assess_entry(rules: &Ruleset, game: &Game, id: UnitId, to: PlotId) -> Entry {
    let Some(u) = game.units.get(id) else {
        return Entry::Known(Landing::Blocked);
    };
    assess_entry_for(rules, game, id, u, to, EntryOptions::default())
}

fn assess_entry_for(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    u: &Unit,
    to: PlotId,
    options: EntryOptions<'_>,
) -> Entry {
    let EntryOptions {
        knowledge,
        formation_capture,
        attack_placement,
        excluded,
    } = options;
    let classify_hidden = knowledge == EntryKnowledge::ClassifyHidden;
    let disclosed_only = knowledge == EntryKnowledge::Disclosed;
    if crate::trade::is_trader(u.kind) {
        return Entry::Known(Landing::Blocked);
    }
    let Some(d) = rules.units.get(u.kind) else {
        return Entry::Known(Landing::Blocked);
    };
    let Some(p) = game.board.get(to) else {
        return Entry::Known(Landing::Blocked);
    };
    let defensive_district = movement::stock_enemy_defensive_district(rules, game, u.owner, to, p);
    if defensive_district.is_some_and(|district| {
        !attack_placement
            || !movement::garrison_depleted(district)
            || !movement::may_enter_defensive_district(rules, game, id, u, d)
    }) {
        return Entry::Known(Landing::Blocked);
    }
    let fortification_blocks_entry =
        { movement::stock_neutral_defensive_district_blocks_entry(rules, game, u.owner, to, p) };
    let capabilities = movement_capabilities(rules, game, id);
    if crate::cliffs::blocked_for(rules, game, u, to)
        || !crate::geography::passable(game, to)
        || fortification_blocks_entry
        || p.city
            .and_then(|id| game.cities.get(id))
            .is_some_and(|c| c.owner != u.owner)
        || !capabilities.is_some_and(|capabilities| {
            if d.domain == Domain::Sea {
                terrain_entry_allowed_with_naval_access(
                    rules,
                    &capabilities,
                    p,
                    !is_water(p) && crate::canals::naval_access(rules, game, to),
                )
            } else {
                step_terrain_entry_allowed(
                    &capabilities,
                    p,
                    false,
                    crate::bridges::step(rules, game, u.plot, to),
                    u.embarked,
                )
            }
        })
        || !movement::border_permission(
            p.owner.is_none_or(|owner| owner == u.owner),
            p.owner.is_some_and(|owner| at_war(game, u.owner, owner)),
            p.owner.is_some_and(|owner| {
                crate::diplomacy::has_open_borders(rules, game, owner, u.owner)
            }),
            movement::ignores_closed_borders(u.kind, d.class)
                || capabilities.is_some_and(|c| c.archaeologist_borders),
        )
    {
        return Entry::Known(Landing::Blocked);
    }
    // Music Censorship is a foreign policy absent from the actor's view.
    let mut hidden = !disclosed_only
        && u.kind == UnitKind::RockBand
        && crate::rock_bands::may_enter(rules, game, id, to) == Some(false);
    if hidden && !classify_hidden {
        return Entry::Known(Landing::Blocked);
    }
    let mut occupants = game
        .units
        .units_at(to)
        .filter(|&(other, _)| other != id && !excluded.contains(&other))
        .peekable();
    let mut people = great_person_occupants(game, |plot| plot == to).peekable();
    let mut landing = Landing::Open;
    if occupants.peek().is_some() || people.peek().is_some() {
        let embarked = crate::bridges::embarked_after(rules, game, u, to);
        let mover = OccupancyLayer::new(d.domain, d.class, embarked);
        let bridge_deck = crate::bridges::deck(rules, game, to);
        let arriving_on_deck = d.domain == Domain::Land && !embarked;
        let surface = bridge_deck.then_some(arriving_on_deck);
        for person in people {
            if disclosed_only
                && person.owner != u.owner
                && !game
                    .players
                    .get(u.owner)
                    .is_some_and(|p| p.visible.contains(&to))
            {
                continue;
            }
            let hostile = at_war(game, u.owner, person.owner);
            let entry = person.landing(mover, d, u.owner, surface, hostile);
            if classify_hidden
                && matches!(entry, Landing::Blocked | Landing::PassThrough)
                && person.owner != u.owner
                && !game
                    .players
                    .get(u.owner)
                    .is_some_and(|p| p.visible.contains(&to))
            {
                hidden = true;
                continue;
            }
            landing = landing.combine(entry);
            if landing == Landing::Blocked {
                return Entry::Known(landing);
            }
        }
        let mut enemy = None;
        for (other, v) in occupants {
            if disclosed_only && !crate::visibility::unit_visible(rules, game, u.owner, other) {
                continue;
            }
            let hostile = at_war(game, u.owner, v.owner);
            if defensive_district.is_some() && hostile && v.hp > 0 {
                movement::AttackPlacementEnemy::consider(
                    &mut enemy,
                    rules,
                    game,
                    &u.kind,
                    (other, v),
                    || crate::air::deployed(game, other),
                );
            }
            if bridge_deck
                && arriving_on_deck != crate::bridges::deck_unit(rules, v.kind, v.embarked)
            {
                continue;
            }
            let entry = occupancy_landing(
                mover,
                OccupancyLayer::for_unit_kind(rules, &v.kind, v.embarked),
                v.owner == u.owner,
                hostile,
                hostile
                    && (crate::tactics::hostile_entry_allowed_for(rules, game, u, other, v)
                        || formation_capture
                            && crate::tactics::stock_escort_can_enter_civilian_tile(
                                rules,
                                game,
                                id,
                                (u.embarked, embarked),
                                (v.kind, v.embarked),
                            )),
                v.kind == UnitKind::Spy,
            );
            if classify_hidden
                && matches!(entry, Landing::Blocked | Landing::PassThrough)
                && !crate::visibility::unit_visible(rules, game, u.owner, other)
            {
                hidden = true;
                continue;
            }
            landing = landing.combine(entry);
            if landing == Landing::Blocked {
                return Entry::Known(landing);
            }
        }
        if let Some(blocker) = enemy.and_then(movement::AttackPlacementEnemy::blocking_unit) {
            if !classify_hidden || crate::visibility::unit_visible(rules, game, u.owner, blocker) {
                return Entry::Known(Landing::Blocked);
            }
            hidden = true;
        }
    }
    if hidden && (landing != Landing::PassThrough || !excluded.is_empty()) {
        Entry::HiddenBlock
    } else {
        Entry::Known(landing)
    }
}

pub fn movement_cost(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
) -> Result<crate::MovementPoints, String> {
    movement::truth_cost(rules, game, id, to)
}
pub fn requirements_met(player: &Player, r: &Requirements) -> bool {
    research_requirements_met(player, r) && r.resource.is_none_or(|key| has_resource(player, key))
}

pub(crate) fn has_resource(player: &Player, key: ResourceKind) -> bool {
    player.resources.get(key).is_some_and(|n| *n > 0)
}

pub(crate) fn research_requirements_met(player: &Player, r: &Requirements) -> bool {
    r.technology
        .as_ref()
        .is_none_or(|k| player.technologies.contains(k))
        && r.civic.as_ref().is_none_or(|k| player.civics.contains(k))
}
/// Ruleset price before game speed and city or owner modifiers.
pub fn production_cost(rules: &Ruleset, p: &Production) -> Option<i32> {
    match p {
        Production::Unit(order) => {
            let unit = rules.units.get(order.kind)?;
            Some(
                if order.formation != UnitFormation::Single && uses_stock_formations(rules, unit) {
                    ProductionBasis::new(unit.cost, 100, order.formation, 0).production(0, None)
                } else {
                    crate::formation_production::production_cost(unit.cost, order)
                },
            )
        }
        Production::Building(k) => rules.buildings.get(*k).map(|d| d.cost),
        Production::District { kind, .. } => rules.districts.get(*kind).map(|d| d.cost),
        Production::Wonder { kind, .. } => rules.wonders.get(*kind).map(|d| d.cost),
        Production::Project(k) => rules
            .projects
            .get(*k)
            .filter(|d| d.process.is_none())
            .map(|d| d.cost),
        Production::Repair(_) => None,
    }
}
/// Current adjacency yields, including governor, city-state, and policy effects.
/// A different district kind on the plot is treated as a hypothetical placement without a host city.
pub fn district_adjacency(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    kind: DistrictKind,
) -> Yields {
    district_adjacency_with_modifiers(
        rules,
        game,
        DistrictAdjacencySite::Plot(plot, kind),
        DistrictAdjacencyMode::Current,
        None,
        None,
    )
}

/// Read the base family's current adjacency using the installed district as its host.
/// Used by the legacy building yield threshold.
pub(crate) fn hosted_district_family_adjacency(
    rules: &Ruleset,
    game: &Game,
    district: &District,
    family: DistrictKind,
) -> Yields {
    district_adjacency_with_modifiers(
        rules,
        game,
        DistrictAdjacencySite::Hosted(district, family),
        DistrictAdjacencyMode::Current,
        None,
        None,
    )
}

/// Modifier-aware adjacency for a placed district, including unfinished construction.
pub(crate) fn placed_district_adjacency(
    rules: &Ruleset,
    game: &Game,
    district: &District,
) -> Yields {
    district_adjacency_with_modifiers(
        rules,
        game,
        DistrictAdjacencySite::Hosted(district, district.kind),
        DistrictAdjacencyMode::Placed,
        None,
        None,
    )
}

/// Adjacency sources at this plot, including flat bonuses such as pantheon adjacency.
/// Historic Moments read this at completion, before yield multipliers and conversions.
pub fn starting_district_adjacency(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    kind: DistrictKind,
) -> Yields {
    district_adjacency_with_modifiers(
        rules,
        game,
        DistrictAdjacencySite::Plot(plot, kind),
        DistrictAdjacencyMode::Starting,
        None,
        None,
    )
}

enum DistrictAdjacencyMode {
    Current,
    CurrentFood,
    Starting,
    Placed,
}

enum DistrictAdjacencySite<'a> {
    Plot(PlotId, DistrictKind),
    Hosted(&'a District, DistrictKind),
}

fn district_adjacency_with_modifiers<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    site: DistrictAdjacencySite<'_>,
    mode: DistrictAdjacencyMode,
    prepared: Option<&CityYieldModifiers<'a>>,
    policies: Option<&ActivePolicySources<'a>>,
) -> Yields {
    let with_yield_modifiers = !matches!(mode, DistrictAdjacencyMode::Starting);
    let (plot, kind) = match site {
        DistrictAdjacencySite::Plot(plot, kind) => (plot, kind),
        DistrictAdjacencySite::Hosted(district, kind) => (district.plot, kind),
    };
    let (Some(def), Some(tile)) = (rules.districts.get(kind), game.board.get(plot)) else {
        return Yields::ZERO;
    };
    let family = rules.district_base(kind);
    let host = match site {
        DistrictAdjacencySite::Plot(..) => tile
            .district
            .and_then(|id| game.districts.get(id))
            .filter(|district| district.kind == kind),
        DistrictAdjacencySite::Hosted(district, _) => Some(district),
    };
    let district = host.filter(|d| d.kind == kind);
    if district.is_some_and(|d| {
        d.pillaged
            || !matches!(mode, DistrictAdjacencyMode::Placed)
                && !crate::production::district_completed(d)
    }) {
        return Yields::ZERO;
    }
    let owned_by = tile
        .owner
        .and_then(|id| game.players.get(id).map(|player| (id, player)));
    let pantheon = owned_by.and_then(|(_, player)| player.pantheon);
    let pantheon_modifiers =
        || crate::religion::pantheon_adjacency_modifiers(rules, pantheon, kind, family);
    // Food can come from the district's base channel, a pantheon adjacency
    // grant, or an Industrial Zone adjacency conversion. The rest of the
    // adjacency rules add other channels or scale channels already present.
    if matches!(mode, DistrictAdjacencyMode::CurrentFood)
        && def.adjacency.food == 0
        && family != DistrictKind::IndustrialZone
        && !pantheon_modifiers().any(|modifier| {
            matches!(modifier.operation, crate::modifier::Operation::Add(crate::modifier::Value::Food(n)) if n != 0)
        })
    {
        return Yields::ZERO;
    }
    let (sources, pantheon_yields) = district_adjacency::ordinary_adjacency(
        rules,
        game,
        plot,
        kind,
        def,
        district,
        pantheon_modifiers(),
    );
    let mut base = def
        .adjacency
        .scale_percent(sources.amount.saturating_add(sources.contribution));
    if with_yield_modifiers && let Some(d) = host {
        base = base.scale_percent(
            100 + crate::diplomacy::citystate_adjacency_percent(game, d.city, family),
        );
        base += crate::diplomacy::adjacency_bonus(game, d.city, family, base);
    }
    let mut adjacency =
        base + crate::ordinary_content::extra_district_adjacency(rules, game, plot, family);
    let Some((owner, _)) = owned_by else {
        return adjacency;
    };
    adjacency += pantheon_yields;
    adjacency = crate::civilization::traits::district_adjacency_with_sources(
        rules,
        game,
        plot,
        kind,
        adjacency,
        Some(sources),
    );
    if with_yield_modifiers && adjacency != Yields::ZERO {
        let city = host.map(|district| district.city);
        let standalone = LazyCell::new(|| {
            let mut adjacency =
                DistrictAdjacencyModifiers::from_policies(rules, game, owner, policies);
            visit_modifiers(
                rules,
                game,
                owner,
                city.and_then(|id| game.cities.get(id)),
                ModifierScope::DistrictAdjacency,
                policies,
                |modifier| adjacency.add_legacy(rules, modifier),
            );
            adjacency
        });
        let applicable = prepared
            .filter(|prepared| prepared.owner == owner && city == Some(prepared.id))
            .map_or_else(
                || &*standalone,
                |prepared| prepared.adjacency(rules, game, policies),
            );
        let facts = DistrictAdjacencyFacts::new(rules, game, owner, city, plot, tile.terrain, kind);
        adjacency = adjacency.scale_percent(100_i32.saturating_add(applicable.percent(&facts)));
        adjacency += crate::ordinary_content::adjacency_conversion_with_sources(
            rules, game, owner, family, adjacency, policies,
        );
    }
    adjacency
}
pub fn can_place_district(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    plot: PlotId,
    kind: DistrictKind,
) -> Result<(), String> {
    construction::truth_can_place_district(rules, game, city, plot, kind)
}
#[derive(Clone, Copy)]
enum AcquisitionMethod {
    Production,
    UpdatingUnit,
    RevoltBuildingSnapshot,
    QueuePromotion,
    Selection,
    Queue,
    Purchase { faith: bool },
}

pub fn can_produce(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
) -> Result<(), String> {
    can_acquire(rules, game, city, item, AcquisitionMethod::Selection)
}

pub(crate) fn can_continue_production(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
) -> Result<(), String> {
    can_acquire(rules, game, city, item, AcquisitionMethod::Production)
}

pub fn can_purchase(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
    faith: bool,
) -> Result<(), String> {
    can_acquire(
        rules,
        game,
        city,
        item,
        AcquisitionMethod::Purchase { faith },
    )
}

pub(crate) fn purchase_assessment(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
    faith: bool,
    catalog: Option<&crate::rules::compiled_construction::ConstructionCatalog<'_, '_>>,
) -> Result<construction::AcquisitionAssessment, String> {
    construction::truth_purchase_assessment(rules, game, city, item, faith, catalog)
}

fn can_acquire(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
    method: AcquisitionMethod,
) -> Result<(), String> {
    construction::truth_can_acquire(rules, game, city, item, method)
}

pub(crate) fn apply_yield_percent(y: Yields, p: Yields) -> Yields {
    Yields {
        food: apply_percent(y.food, p.food),
        production: apply_percent(y.production, p.production),
        gold: apply_percent(y.gold, p.gold),
        science: apply_percent(y.science, p.science),
        culture: apply_percent(y.culture, p.culture),
        faith: apply_percent(y.faith, p.faith),
    }
}

pub(crate) fn apply_percent(value: i32, percent: i32) -> i32 {
    (i64::from(value) * (100 + i64::from(percent)) / 100)
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}
pub(crate) fn city_context<'a>(game: &'a Game, city: &City) -> Context<'a> {
    let player = game.players.get(city.owner);
    Context {
        terrain: game.board.get(city.plot).map(|p| p.terrain),
        technologies: player.map(|p| &p.technologies),
        civics: player.map(|p| &p.civics),
        at_war: game.players.ids().any(|id| at_war(game, city.owner, id)),
        capital: player
            .and_then(|p| p.capital)
            .and_then(|id| game.cities.get(id))
            .is_some_and(|capital| capital.plot == city.plot),
        population: city.population,
        ..Context::default()
    }
}

pub(crate) fn unit_modifier_effects<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    unit: &Unit,
    class: UnitClass,
) -> impl Iterator<Item = &'a Effect> {
    let terrain = game.board.get(unit.plot).map(|p| p.terrain);
    unit_modifier_effects_for(rules, game, unit.owner, class, terrain)
}

fn unit_modifier_effects_for<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    class: UnitClass,
    terrain: Option<Terrain>,
) -> impl Iterator<Item = &'a Effect> {
    let context = unit_modifier_context(game, owner, class, terrain);
    unit_modifiers(rules, game, owner)
        .filter(move |m| m.condition.matches(&context))
        .map(|m| &m.effect)
}

fn unit_modifier_context(
    game: &Game,
    owner: PlayerId,
    class: UnitClass,
    terrain: Option<Terrain>,
) -> Context<'_> {
    let player = game.players.get(owner);
    Context {
        terrain,
        technologies: player.map(|p| &p.technologies),
        civics: player.map(|p| &p.civics),
        at_war: game.players.ids().any(|id| at_war(game, owner, id)),
        unit_class: Some(class),
        ..Context::default()
    }
}

fn unit_modifiers<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
) -> impl Iterator<Item = &'a Modifier> {
    modifiers(rules, game, owner, None)
        .into_iter()
        .filter(|m| m.target == Target::Unit)
}

/// A city yield read and its district adjacency reads see the same modifier
/// sources. Keep those sources scoped to this immutable read.
struct CityYieldModifiers<'a> {
    id: CityId,
    owner: PlayerId,
    modifiers: Vec<&'a Modifier>,
    adjacency: OnceCell<DistrictAdjacencyModifiers<'a>>,
}

impl<'a> CityYieldModifiers<'a> {
    fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        id: CityId,
        city: &'a City,
        policies: Option<&ActivePolicySources<'a>>,
    ) -> Self {
        let local = game
            .board
            .get(city.plot)
            .is_some_and(|plot| plot.city == Some(id))
            .then_some(id);
        let modifiers = collect_modifiers(
            rules,
            game,
            city.owner,
            Some(city),
            ModifierScope::City(local),
            policies,
        );
        Self {
            id,
            owner: city.owner,
            modifiers,
            adjacency: OnceCell::new(),
        }
    }

    fn adjacency(
        &self,
        rules: &'a Ruleset,
        game: &'a Game,
        policies: Option<&ActivePolicySources<'a>>,
    ) -> &DistrictAdjacencyModifiers<'a> {
        self.adjacency.get_or_init(|| {
            let mut adjacency =
                DistrictAdjacencyModifiers::from_policies(rules, game, self.owner, policies);
            for modifier in &self.modifiers {
                adjacency.add_legacy(rules, modifier);
            }
            adjacency
        })
    }
}

enum ModifierScope {
    All,
    City(Option<CityId>),
    CityAmenities(Option<CityId>),
    CityDistrictProduction(DistrictKind),
    DistrictAdjacency,
}

pub(crate) fn modifiers<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    city: Option<&'a City>,
) -> Vec<&'a Modifier> {
    collect_modifiers(rules, game, owner, city, ModifierScope::All, None)
}

fn collect_modifiers<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    city: Option<&'a City>,
    scope: ModifierScope,
    policies: Option<&ActivePolicySources<'a>>,
) -> Vec<&'a Modifier> {
    let mut result = Vec::new();
    visit_modifiers(rules, game, owner, city, scope, policies, |modifier| {
        result.push(modifier);
    });
    result
}

fn visit_modifiers<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    city: Option<&'a City>,
    scope: ModifierScope,
    policies: Option<&ActivePolicySources<'a>>,
    mut visit: impl FnMut(&'a Modifier),
) {
    let Some(player) = game.players.get(owner) else {
        return;
    };
    let city_only = !matches!(scope, ModifierScope::All);
    let local = match scope {
        ModifierScope::All
        | ModifierScope::CityDistrictProduction(_)
        | ModifierScope::DistrictAdjacency => None,
        ModifierScope::City(city) | ModifierScope::CityAmenities(city) => city,
    };
    let selects = |modifier: &&Modifier| {
        (!city_only || modifier.target == Target::City)
            && match scope {
                ModifierScope::CityAmenities(_) => matches!(modifier.effect, Effect::Amenities(_)),
                ModifierScope::DistrictAdjacency => {
                    matches!(modifier.effect, Effect::DistrictAdjacencyPercent { .. })
                }
                ModifierScope::CityDistrictProduction(district) => {
                    matches!(modifier.effect, Effect::ProductionPercent(_))
                        && matches!(
                            modifier.condition,
                            crate::modifier::Condition::District(kind) if kind == district
                        )
                }
                _ => true,
            }
    };
    player.modifiers.iter().filter(selects).for_each(&mut visit);
    civilization::modifiers(rules, player)
        .filter(selects)
        .for_each(&mut visit);
    if let Some(profile) = city_state_production::profile(rules, player)
        && selects(&&profile.city)
    {
        visit(&profile.city);
    }
    if let Some(government) = player
        .active_government()
        .and_then(|key| rules.governments.get(key))
    {
        government
            .modifiers
            .iter()
            .filter(selects)
            .for_each(&mut visit);
    }
    for (_, policy) in ActivePolicySources::definitions(rules, game, owner, policies) {
        policy
            .generic_modifiers()
            .filter(selects)
            .for_each(&mut visit);
    }
    // Empire effects apply once per source; local effects stay with their owning city.
    let relevant = |source: &City, m: &&Modifier| {
        selects(m)
            && (matches!(m.target, Target::Player | Target::Unit)
                || city.is_some_and(|requested| requested.plot == source.plot))
    };
    let mut add_city = |id, source: &'a City| {
        source
            .modifiers
            .iter()
            .filter(|m| relevant(source, m))
            .for_each(&mut visit);
        for (_, _, _, building) in
            crate::ordinary_content::intact_building_definitions(rules, game, id)
        {
            building
                .modifiers
                .iter()
                .filter(|m| relevant(source, m))
                .for_each(&mut visit);
        }
    };
    if let Some(id) = local {
        if let Some(source) = city {
            add_city(id, source);
        }
    } else {
        for (id, source) in game.cities.iter().filter(|(_, c)| {
            c.owner == owner
                && (!city_only || city.is_some_and(|requested| requested.plot == c.plot))
        }) {
            add_city(id, source);
        }
    }
    for (kind, id) in game.world.operational_wonders() {
        if local.is_none_or(|local| local == *id)
            && let Some(source) = game.cities.get(*id).filter(|c| c.owner == owner)
            && let Some(w) = rules.wonders.get(*kind)
        {
            w.modifiers
                .iter()
                .filter(|m| relevant(source, m))
                .for_each(&mut visit);
        }
    }
    if let Some(religion) = player.religion.and_then(|id| game.world.religions.get(id)) {
        for belief in religion.beliefs.iter() {
            if let Some(b) = rules.beliefs.get(belief) {
                b.modifiers.iter().filter(selects).for_each(&mut visit);
            }
        }
    }
}

/// Return the first eligible plot for a grant or a specialized acquisition.
/// Ordinary city training and purchases use the recruitment deployment order.
pub fn deployment_plot(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: UnitKind,
) -> Option<PlotId> {
    construction::truth_unit_deployment(rules, game, city, key).map(|deployment| deployment.plot)
}

fn trade_capable_order<'a>(rules: &Ruleset, item: &'a Production) -> Option<&'a UnitKind> {
    let Production::Unit(order) = item else {
        return None;
    };
    rules
        .units
        .get(order.kind)
        .is_some_and(|def| def.can_trade)
        .then_some(&order.kind)
}

/// Every owned installed trade-capable unit occupies acquisition capacity, idle or active.
/// Explicit grants use their own source rules; this does not constrain the spawn factory.
pub fn owned_trader_count(rules: &Ruleset, game: &Game, actor: PlayerId) -> usize {
    game.players
        .get(actor)
        .into_iter()
        .flat_map(|player| &player.units)
        .filter_map(|id| game.units.get(*id))
        .filter(|unit| {
            unit.owner == actor && rules.units.get(unit.kind).is_some_and(|def| def.can_trade)
        })
        .count()
}

#[derive(Default)]
struct StockTraderUsage {
    live_traders: usize,
    current_orders: BTreeSet<CityId>,
}

fn stock_trader_usage(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> BTreeMap<UnitKind, StockTraderUsage> {
    let mut usage = BTreeMap::<_, StockTraderUsage>::new();
    // Live roster slots include units that were created without a legal plot.
    for id in game.units.ids_for_owner_in_slot_order(actor) {
        let kind = match game.units.get(id) {
            Some(unit) if unit.hp > 0 => Some(&unit.kind),
            Some(_) => None,
            None => game.units.unplaced(id).map(|unit| &unit.kind),
        };
        if let Some(kind) = kind
            && rules.units.get(*kind).is_some_and(|def| def.can_trade)
            && !crate::diplomacy::is_levied_unit(game, id)
        {
            usage.entry(*kind).or_default().live_traders += 1;
        }
    }
    let Some(player) = game.players.get(actor) else {
        return usage;
    };
    // Only the order currently at the front reserves capacity for other cities.
    for &id in &player.cities {
        if let Some(kind) = game
            .cities
            .get(id)
            .filter(|city| city.owner == actor)
            .and_then(|city| city.production.as_ref())
            .and_then(|item| trade_capable_order(rules, item))
        {
            usage.entry(*kind).or_default().current_orders.insert(id);
        }
    }
    usage
}

struct TraderRecruitmentCapacity {
    slots: usize,
    usage: BTreeMap<UnitKind, StockTraderUsage>,
}

impl TraderRecruitmentCapacity {
    fn new(rules: &Ruleset, game: &Game, actor: PlayerId) -> Self {
        Self {
            slots: trade_capacity(rules, game, actor),
            usage: stock_trader_usage(rules, game, actor),
        }
    }

    fn is_available(&self, city: CityId, kind: &UnitKind) -> bool {
        let used = self.usage.get(kind).map_or(0, |usage| {
            let other_orders =
                usage.current_orders.len() - usize::from(usage.current_orders.contains(&city));
            usage.live_traders.saturating_add(other_orders)
        });
        used < self.slots
    }
}

/// Empire trade capacity; global sources apply once, local building/wonder sources once per instance.
pub fn trade_capacity(rules: &Ruleset, game: &Game, actor: PlayerId) -> usize {
    let Some(player) = game.players.get(actor) else {
        return 0;
    };
    let context = Context {
        technologies: Some(&player.technologies),
        civics: Some(&player.civics),
        at_war: game.players.ids().any(|id| at_war(game, actor, id)),
        ..Context::default()
    };
    let bonus: i64 = modifiers(rules, game, actor, None)
        .iter()
        .filter(|m| m.target == Target::Player && m.condition.matches(&context))
        .filter_map(|m| {
            if let Effect::TradeCapacity(n) = m.effect {
                Some(i64::from(n))
            } else {
                None
            }
        })
        .sum();
    // Foreign Trade supplies the initial slot only while its civic is installed and completed.
    let initial = i64::from(
        rules
            .civics
            .contains_key(&ResearchKey::Civic(CivicId::ForeignTrade))
            && player.civics.contains(&CivicId::ForeignTrade),
    );
    (initial
        + bonus
        + crate::culture::trade_capacity_bonus(game, actor) as i64
        + crate::congress::trade_capacity_bonus(game, actor) as i64
        + crate::civilization::complete::trade_capacity_bonus(rules, game, actor) as i64
        + crate::ordinary_content::trade_capacity_bonus(rules, game, actor) as i64
        + crate::ordinary_content::building_trade_capacity(rules, game, actor) as i64)
        .max(0) as usize
}

/// Production-only bonuses are evaluated against the selected item, so unit policies
/// cannot multiply unrelated city yields or district construction.
pub fn production_yield(rules: &Ruleset, game: &Game, city: CityId, base: i32) -> i32 {
    if game
        .cities
        .get(city)
        .and_then(|c| c.production.as_ref())
        .is_some_and(|item| crate::fortifications::recovery(rules, item))
    {
        let percent = production_percent(rules, game, city);
        let work = crate::fortifications::modified_repair_work(rules, game, city, base, percent);
        crate::fortifications::repair_work_hundredths(work)
    } else {
        stock_production_work_rate(rules, game, city).quote(base)
    }
}

pub(crate) fn stock_production_work_rate(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
) -> crate::production::WorkRate {
    use crate::production::{WorkRate, government_factor_q8, mul_q8, percent_q8};
    let Some(c) = game.cities.get(city) else {
        return WorkRate(0);
    };
    let Some(order) = &c.production else {
        return WorkRate(256);
    };
    if let Production::Unit(order) = order {
        return WorkRate(
            crate::production_rules::adapter::unit_order_stock_factor(rules, game, city, order)
                .unwrap_or(0),
        );
    }
    let Some(terms) = item_production_terms(rules, game, city) else {
        return WorkRate(0);
    };
    let delta = |p: i32| percent_q8(i64::from(p));
    let factor = |p: i32| government_factor_q8(i64::from(p));
    let category = 256 + terms.sources.q8 + terms.extra_category_q8;
    let factor = match terms.category {
        ProductionCategory::Building => mul_q8(
            mul_q8(factor(terms.city_river), category),
            factor(terms.building_district),
        ),
        ProductionCategory::Wonder => {
            let city = 256
                + delta(terms.city_wonder)
                + delta(terms.site_river)
                + delta(terms.natural_wonder);
            let government = 256 + delta(terms.government);
            mul_q8(city, mul_q8(category, government))
        }
        ProductionCategory::District => [
            factor(terms.government),
            factor(terms.site_river),
            factor(terms.natural_wonder),
            factor(terms.city_river),
        ]
        .into_iter()
        .fold(category, mul_q8),
        ProductionCategory::Project => mul_q8(
            category + delta(terms.government),
            256 + delta(terms.created_building),
        ),
        ProductionCategory::Other => category,
    };
    WorkRate(factor)
}

enum ProductionCategory {
    Building,
    Wonder,
    District,
    Project,
    Other,
}

struct ItemProductionTerms {
    category: ProductionCategory,
    sources: ProductionSourceSums,
    government: i32,
    site_river: i32,
    city_river: i32,
    city_wonder: i32,
    natural_wonder: i32,
    building_district: i32,
    created_building: i32,
    extra_category_q8: i64,
}

#[derive(Default)]
struct ProductionSourceSums {
    percent: i64,
    q8: i64,
}

impl ProductionSourceSums {
    fn add(&mut self, amount: i32) {
        let amount = i64::from(amount);
        self.percent += amount;
        self.q8 += crate::production::percent_q8(amount);
    }
}

pub(crate) fn production_percent(rules: &Ruleset, game: &Game, city: CityId) -> i64 {
    let Some(c) = game.cities.get(city) else {
        return -100;
    };
    let Some(selected) = c.production.as_ref() else {
        return 0;
    };
    if let Production::Unit(order) = selected {
        return crate::production_rules::adapter::unit_order_production_percent(
            rules, game, city, order,
        )
        .unwrap_or(-100);
    }
    item_production_terms(rules, game, city).map_or(-100, |terms| {
        [
            terms.government,
            terms.site_river,
            terms.city_river,
            terms.city_wonder,
            terms.natural_wonder,
            terms.building_district,
        ]
        .into_iter()
        .map(i64::from)
        .sum::<i64>()
            + terms.sources.percent
    })
}

fn item_production_terms(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
) -> Option<ItemProductionTerms> {
    use crate::tactics::RepairTarget;
    let c = game.cities.get(city)?;
    let selected = c.production.as_ref()?;
    let player = game.players.get(c.owner)?;

    let installed = match selected {
        Production::Repair(target) => match target {
            RepairTarget::Building { building, .. } => Some(Production::Building(*building)),
            RepairTarget::Wonder(plot) => crate::production::pillaged_wonder_at(game, city, *plot)
                .map(|kind| Production::Wonder {
                    kind: kind.clone(),
                    plot: *plot,
                    layout: crate::production::wonder_layout(game, *plot)
                        .cloned()
                        .unwrap_or_default(),
                }),
            RepairTarget::District(_) => None,
        },
        _ => None,
    };
    let p = installed.as_ref().unwrap_or(selected);
    let construction_plot = match p {
        Production::District { plot, .. } | Production::Wonder { plot, .. } => Some(*plot),
        _ => None,
    };
    let site_river = crate::civilization::traits::production_on_river_percent(
        rules,
        game,
        player,
        construction_plot,
    );
    let city_river = crate::civilization::complete::adjacent_city_river_production_percent(
        rules, game, c, player, p,
    );
    let plaza = crate::civilization::complete::government_plaza_production_percent(
        rules, game, c, player, p,
    );
    let trait_percent = crate::civilization::traits::contextual_production_percent_at(
        rules,
        game,
        city,
        p,
        construction_plot,
    ) - site_river
        - city_river
        - { plaza };
    let building_district = match p {
        Production::Building(key) => {
            crate::congress::building_district_production_percent(rules, game, *key)
        }
        _ => 0,
    };
    let religion_percent = match p {
        Production::District { .. } => 0,
        _ => crate::religion::production_bonus(rules, game, city, p),
    };
    let citystate_percent = crate::diplomacy::citystate_production_percent(game, city, p);
    let city_wonder = if matches!(p, Production::Wonder { .. }) {
        citystate_percent
    } else {
        0
    };
    let mut sources = ProductionSourceSums::default();
    for percent in [
        trait_percent,
        crate::congress::production_percent(rules, game, p) - building_district,
        match p {
            Production::Project(key)
                if crate::space_race::SpaceProject::from_kind(*key).is_some() =>
            {
                crate::congress::space_production_bonus(game, c.owner)
            }
            _ => 0,
        },
        civilization::production_percent(rules, player, p),
        crate::diplomacy::production_percent(game, city, p),
        religion_percent,
        crate::culture::production_percent(rules, game, city, p),
        crate::ordinary_content::infrastructure_production_percent(rules, game, city, p),
        match p {
            Production::Building(_) => crate::culture::corporation_city_bonus(
                game,
                city,
                crate::culture::IndustryBonus::Buildings,
            ),
            _ => 0,
        },
        crate::environment::production_percent(rules, game, c.owner, p),
        citystate_percent - city_wonder,
    ] {
        sources.add(percent);
    }
    for percent in crate::ordinary_content::policy_production_percents(rules, game, city, p) {
        sources.add(percent);
    }
    if let Some(profile) = city_state_production::profile(rules, player) {
        let category = game
            .systems
            .diplomacy
            .city_states
            .get(&c.owner)
            .map(|state| state.category);
        let district_repair = match p {
            Production::Repair(RepairTarget::District(id)) => game
                .districts
                .get(*id)
                .filter(|district| district.city == city)
                .map(|district| Production::District {
                    kind: district.kind.clone(),
                    plot: district.plot,
                    layout: district.layout.clone(),
                }),
            _ => None,
        };
        for percent in profile.item_percents(rules, category, district_repair.as_ref().unwrap_or(p))
        {
            sources.add(percent);
        }
    }
    let wonder_percent =
        crate::ordinary_content::wonder_infrastructure_production_percent(rules, game, city, p);
    let mut extra_category_q8 = {
        use crate::production::percent_q8;
        percent_q8(i64::from(wonder_percent))
            - match p {
                Production::District { .. }
                | Production::Building(_)
                | Production::Wonder { .. } => {
                    crate::ordinary_content::kilwa_production_q8(rules, game, city, c.owner, false)
                }
                _ => 0,
            }
    };
    if let Production::District { kind, .. } = p {
        // City-targeted sources follow the recipient plot even for duplicate or detached cities.
        visit_modifiers(
            rules,
            game,
            c.owner,
            Some(c),
            ModifierScope::CityDistrictProduction(rules.district_base(*kind)),
            None,
            |modifier| {
                if let Effect::ProductionPercent(percent) = modifier.effect {
                    sources.add(percent);
                }
            },
        );
    }
    let mut created_building = 0;
    let category = match p {
        Production::Building(_) => ProductionCategory::Building,
        Production::Wonder { .. } => ProductionCategory::Wonder,
        Production::District { .. } => ProductionCategory::District,
        Production::Project(key) => {
            if let Some(building) = crate::environment::conversion_target(*key) {
                let district =
                    crate::congress::building_district_production_percent(rules, game, building);
                let building = Production::Building(building);
                created_building =
                    crate::congress::production_percent(rules, game, &building) - district;
            }
            let completions =
                crate::research::ResearchKind::Technology.repeatable_completions(player);
            if !crate::fortifications::recovery(rules, p) {
                let repeats = completions.min(i32::MAX as u64 / 5) as i64;
                extra_category_q8 += repeats * crate::production::percent_q8(5);
            } else {
                sources.add(completions.saturating_mul(5).min(i32::MAX as u64) as i32);
            }
            ProductionCategory::Project
        }
        _ => ProductionCategory::Other,
    };
    let government =
        crate::government::abilities(rules, game, c.owner).map_or(0, |a| match category {
            ProductionCategory::District => a.district_production_percent,
            ProductionCategory::Wonder => a.wonder_production_percent,
            ProductionCategory::Project => a.project_production_percent,
            _ => 0,
        });
    let natural_wonder =
        construction_plot.map_or(0, |plot| crate::geography::production_bonus(game, plot));
    Some(ItemProductionTerms {
        category,
        sources,
        government,
        site_river,
        city_river,
        city_wonder,
        natural_wonder,
        building_district,
        created_building,
        extra_category_q8,
    })
}

/// Remaining price after era pricing and the item's current investment.
pub fn research_cost(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    key: &crate::research::ResearchKey,
    civic: bool,
) -> Option<i32> {
    let kind = crate::research::ResearchKind::from_civic(civic);
    let player = game.players.get(owner)?;
    if !crate::research::layout::revealed(rules, game, kind, player, key) {
        return None;
    }
    crate::research::remaining_cost(
        rules,
        game,
        owner,
        crate::research::ResearchKind::from_civic(civic),
        key,
    )
}

/// Total Production required to complete this order in the current game.
pub fn production_cost_in_city(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
) -> Option<i32> {
    if crate::fortifications::recovery(rules, item) {
        game.cities.get(city)?;
        return Some(crate::fortifications::remaining_work(rules, game, city));
    }
    let speed = crate::environment::speed_percent(game);
    if let Production::Unit(order) = item {
        let unit = rules.units.get(order.kind)?;
        let stock_progression = has_stock_unit_progression(order.kind);
        let stock_formation =
            order.formation != UnitFormation::Single && uses_stock_formations(rules, unit);
        if stock_progression || stock_formation {
            let owner = game.cities.get(city)?.owner;
            let percent = crate::ordinary_content::unit_production_cost_percent(
                rules, game, owner, order.kind,
            );
            let facility_discount = crate::formation_production::city_formation_discount_percent(
                rules,
                game,
                city,
                unit.domain,
            );
            let mercenary = if unit.formation_class() == FormationClass::Civilian {
                None
            } else {
                MercenaryCompanies::active(game)
            };
            return Some(
                ProductionBasis::new(
                    stock_unit_production(rules, game, owner, order.kind, unit.cost),
                    speed,
                    order.formation,
                    facility_discount,
                )
                .production(percent, mercenary),
            );
        }
    }
    let cost = production_cost_basis(rules, game, city, item)?;
    if let Production::Project(key) = item
        && rules
            .projects
            .get(*key)
            .is_some_and(|p| p.district_economy.is_some())
    {
        let whole_cost = scale_production_cost(cost / 100, speed);
        return Some(whole_cost.min(i32::MAX / 100) * 100);
    }
    let scaled = match item {
        Production::Unit(_) | Production::Wonder { .. } => true,
        Production::District { kind, plot, .. } => {
            district_production_reservation(rules, game, city, kind, *plot)
                .map_or_else(|| false, |district| !district.construction_cost_is_fixed)
        }
        Production::Building(key) => *key != BuildingKind::FloodBarrier,
        Production::Project(_) => true,
        Production::Repair(_) => false,
    };
    Some(if scaled {
        scale_production_cost(cost, speed)
    } else {
        cost
    })
}

pub(crate) fn scale_production_cost(cost: i32, percent: u32) -> i32 {
    if cost <= 0 {
        return cost;
    }
    (i64::from(cost) * i64::from(percent) / 100).clamp(1, i64::from(i32::MAX)) as i32
}

pub(crate) fn unit_production_cost_basis(unit: &UnitDef, order: &UnitOrder, percent: i32) -> i32 {
    apply_percent(
        crate::formation_production::production_cost(unit.cost, order),
        percent,
    )
}

fn district_production_reservation<'a>(
    _rules: &Ruleset,
    game: &'a Game,
    city: CityId,
    kind: &DistrictKind,
    plot: PlotId,
) -> Option<&'a District> {
    crate::production::placed_district(game, city, kind, plot)
        .and_then(|id| game.districts.get(id))
        .filter(|district| district.construction_cost > 0)
}

/// Current cost basis. Stock district quotes already include Game Speed.
pub(crate) fn production_cost_basis(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
) -> Option<i32> {
    if crate::fortifications::recovery(rules, item) {
        game.cities.get(city)?;
        return Some(crate::fortifications::unscaled_repair_cost(
            rules, game, city,
        ));
    }
    if let Production::Repair(target) = item {
        crate::tactics::repair_cost(rules, game, city, target)
    } else if matches!(item, Production::Building(k) if *k == BuildingKind::FloodBarrier) {
        game.cities.get(city)?;
        Some(crate::environment::flood_barrier_cost(game, city))
    } else if let Production::District { kind, plot, .. } = item {
        if let Some(district) = district_production_reservation(rules, game, city, kind, *plot) {
            Some(district.construction_cost)
        } else {
            crate::city_economy::district_cost(rules, game, city, *kind)
        }
    } else if let Production::Unit(key) = item {
        let owner = game.cities.get(city)?.owner;
        let unit = rules.units.get(key.kind)?;
        if has_stock_unit_progression(key.kind) {
            return Some(
                ProductionBasis::new(
                    stock_unit_production(rules, game, owner, key.kind, unit.cost),
                    100,
                    key.formation,
                    0,
                )
                .production(
                    crate::ordinary_content::unit_production_cost_percent(
                        rules, game, owner, key.kind,
                    ),
                    None,
                ),
            );
        }
        Some(unit_production_cost_basis(
            unit,
            key,
            crate::ordinary_content::unit_production_cost_percent(rules, game, owner, key.kind),
        ))
    } else if let Production::Project(key) = item
        && rules.projects.get(*key)?.district_economy.is_some()
    {
        let owner = game.cities.get(city)?.owner;
        Some(crate::production::district_projects::cost_basis(
            rules,
            game.players.get(owner)?,
            production_cost(rules, item)?,
        ))
    } else {
        production_cost(rules, item)
    }
}

/// Signed strength difference from each actor's canonical diplomatic visibility bonus.
pub fn diplomatic_combat_bonus(game: &Game, attacker: PlayerId, defender: PlayerId) -> i32 {
    crate::diplomacy::visibility_combat_bonus(game, attacker, defender)
        - crate::diplomacy::visibility_combat_bonus(game, defender, attacker)
}

/// Current route output from the canonical trade model.
pub fn trade_route_yields(rules: &Ruleset, game: &Game, route: &TradeRoute) -> Yields {
    crate::trade::route_yields(rules, game, route)
}

/// Tile output in the context of a city's citizen assignment.
pub fn worked_plot_yields(rules: &Ruleset, game: &Game, city: CityId, plot: PlotId) -> Yields {
    composed_plot_yields(rules, game, city, plot, false)
}

/// Composed plot yields for one city while its plot yield inputs remain unchanged.
/// Reuse the allocation when discarding the contents at a settlement boundary.
#[derive(Default)]
pub(crate) struct WorkedPlotYieldSnapshot {
    plots: std::cell::RefCell<Vec<(PlotId, Yields)>>,
}

impl WorkedPlotYieldSnapshot {
    pub(crate) fn clear(&mut self) {
        self.plots.get_mut().clear();
    }

    pub(crate) fn populated(&self) -> Option<&Self> {
        (!self.plots.borrow().is_empty()).then_some(self)
    }

    pub(crate) fn get(&self, plot: PlotId) -> Option<Yields> {
        self.plots
            .borrow()
            .iter()
            .find_map(|&(id, yields)| (id == plot).then_some(yields))
    }

    fn read_or_compose(&self, plot: PlotId, compose: &impl Fn(PlotId) -> Yields) -> Yields {
        if let Some(yields) = self.get(plot) {
            return yields;
        }
        let yields = compose(plot);
        self.plots.borrow_mut().push((plot, yields));
        yields
    }
}

/// Borrow the city and its owner's rules once for a set of candidate plots.
pub(crate) fn worked_plot_yields_for_city<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    id: CityId,
    city: &'a City,
    improvements: Option<&'a CompiledImprovements>,
) -> impl Fn(PlotId) -> Yields + 'a {
    worked_plot_yields_with_sources(rules, game, id, city, improvements, None)
}

fn worked_plot_yields_with_sources<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    id: CityId,
    city: &'a City,
    improvements: Option<&'a CompiledImprovements>,
    policies: Option<&'a ActivePolicySources<'a>>,
) -> impl Fn(PlotId) -> Yields + 'a {
    let owner = LazyCell::new(|| {
        let player = game.players.get(city.owner)?;
        let abilities = civilization::ability_sources(rules, player);
        let traits = civilization::traits::RuleTraits::from_sources(abilities);
        Some(PlotYieldOwner {
            player,
            abilities,
            traits,
        })
    });
    let wonders = LazyCell::new(|| wonder_yield_sources(game));
    let buildings = crate::ordinary_content::PreparedPlotBuildingYields::new(rules, game, id, city);
    move |plot| {
        composed_plot_yields_in_city(
            rules,
            game,
            id,
            city,
            plot,
            false,
            PlotYieldContext {
                improvements,
                policies,
                owner: owner.as_ref(),
                scope: PlotYieldScope::City {
                    wonders: &wonders,
                    buildings: &buildings,
                },
            },
        )
    }
}

/// Improvement and external tile bonuses, before city-wide multipliers. Does not
/// require a citizen assignment. The caller checks Flight, capability and range.
pub(crate) fn flight_plot_yields(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    plot: PlotId,
) -> Yields {
    composed_plot_yields(rules, game, city, plot, true)
}

fn composed_plot_yields(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    plot: PlotId,
    flight: bool,
) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    composed_plot_yields_in_city(
        rules,
        game,
        city,
        c,
        plot,
        flight,
        PlotYieldContext::default(),
    )
}

fn composed_plot_yields_in_city<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
    c: &City,
    plot: PlotId,
    flight: bool,
    context: PlotYieldContext<'_, 'a>,
) -> Yields {
    let Some(tile) = game.board.get(plot) else {
        return Yields::ZERO;
    };
    if !c.territory.contains(&plot) || tile.owner != Some(c.owner) {
        return Yields::ZERO;
    }
    if plot_yields_blocked_by_hazards(game, plot) {
        return Yields::ZERO;
    }
    let policies = context.policies;
    let buildings = match context.scope {
        PlotYieldScope::City { buildings, .. } => Some(buildings),
        _ => None,
    };
    let base = tile_yields_after_hazards(
        rules,
        game,
        plot,
        tile,
        || revealed_tile_resource(rules, game, c.owner, tile),
        flight,
        context,
    ) + crate::diplomacy::citystate_plot_yields(rules, game, city, plot)
        + crate::diplomacy::special_improvement_yields(rules, game, city, plot);
    crate::ordinary_content::plot_yields_from_base(rules, game, city, plot, base, policies, || {
        match buildings {
            Some(buildings) => buildings.for_plot(plot, tile),
            None => crate::ordinary_content::ordinary_building_plot_yields(rules, game, city, plot),
        }
    })
}

/// Civilization restrictions on a potential route; action validation adds trader,
/// capacity, range and visibility requirements.
pub fn trade_allowed(
    rules: &Ruleset,
    game: &Game,
    origin: CityId,
    destination: CityId,
) -> Result<(), String> {
    crate::civilization::complete::trade_allowed(rules, game, origin, destination)
}

pub fn purchase_percent(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
    faith: bool,
) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 100;
    };
    let quotes = PurchaseQuotes::new(rules, game, c.owner);
    let city_quotes = CityPurchaseQuotes::new(&quotes, city, c);
    match item {
        Production::Unit(order) => {
            let kind = order.kind;
            let unit = rules.units.get(order.kind);
            let percent = city_quotes.unit_percent(kind, unit, faith);
            let retained = match unit {
                Some(unit)
                    if order.formation != UnitFormation::Single
                        && (uses_stock_formations(rules, unit)
                            || faith && uses_stock_nihang_basis(rules, kind, unit)) =>
                {
                    100 - city_quotes.formation_discount_percent(unit.domain)
                }
                _ => formation_purchase_retained(
                    order,
                    city_quotes.academy_gold_discount(unit, faith),
                ),
            };
            apply_percent(percent, retained - 100)
        }
        Production::Building(kind) => city_quotes.non_unit_percent(Some(*kind), faith),
        _ => city_quotes.non_unit_percent(None, faith),
    }
}

pub fn faith_purchase_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    item: &Production,
) -> bool {
    let quotes = PurchaseQuotes::new(rules, game, actor);
    match item {
        Production::Unit(order) => {
            quotes.allows_faith_unit(order.kind, rules.units.get(order.kind))
        }
        Production::Building(key) => quotes.allows_faith_building(*key, rules.buildings.get(*key)),
        _ => false,
    }
}

/// Currency cost only; callers validate production eligibility and affordability separately.
pub fn purchase_cost(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
    item: &Production,
    faith: bool,
) -> Option<i32> {
    PurchaseQuotes::new(rules, game, actor).cost(city, item, faith)
}

/// Quotes derived from an immutable game for one player.
struct PurchaseQuotes<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: Option<&'a Player>,
    speed: u32,
    government: OnceCell<Option<&'a GovernmentAbilities>>,
    abilities: OnceCell<crate::civilization::complete::PurchaseAbilities>,
    policies: OnceCell<crate::ordinary_content::PurchasePolicyEffects>,
    land_faith_purchase: OnceCell<bool>,
    military_percent: [OnceCell<i32>; 2],
    mercenary_companies: OnceCell<Option<MercenaryCompanies>>,
    research_progress_percent: OnceCell<i32>,
}

impl<'a> PurchaseQuotes<'a> {
    fn new(rules: &'a Ruleset, game: &'a Game, actor: PlayerId) -> Self {
        Self {
            rules,
            game,
            actor,
            player: game.players.get(actor),
            speed: crate::environment::speed_percent(game),
            government: OnceCell::new(),
            abilities: OnceCell::new(),
            policies: OnceCell::new(),
            land_faith_purchase: OnceCell::new(),
            military_percent: Default::default(),
            mercenary_companies: OnceCell::new(),
            research_progress_percent: OnceCell::new(),
        }
    }

    fn government_discount(&self, faith: bool) -> i32 {
        self.government
            .get_or_init(|| crate::government::abilities(self.rules, self.game, self.actor))
            .map_or(0, |government| {
                if faith {
                    government.faith_purchase_discount
                } else {
                    government.gold_purchase_discount
                }
            })
    }

    fn abilities(&self) -> &crate::civilization::complete::PurchaseAbilities {
        self.abilities.get_or_init(|| {
            crate::civilization::complete::PurchaseAbilities::new(self.rules, self.player)
        })
    }

    fn policies(&self) -> &crate::ordinary_content::PurchasePolicyEffects {
        self.policies.get_or_init(|| {
            crate::ordinary_content::PurchasePolicyEffects::collect(
                self.rules, self.game, self.actor,
            )
        })
    }

    fn military_percent(&self, faith: bool) -> i32 {
        *self.military_percent[usize::from(faith)].get_or_init(|| {
            let currency = if faith {
                Currency::Faith
            } else {
                Currency::Gold
            };
            crate::congress::purchase_percent(self.game, currency.into())
        })
    }

    fn research_progress_percent(&self) -> i32 {
        *self.research_progress_percent.get_or_init(|| {
            self.player.map_or(0, |player| {
                crate::city_economy::research_progress_percent(self.rules, player)
            })
        })
    }

    fn allows_faith_unit(&self, key: UnitKind, unit: Option<&UnitDef>) -> bool {
        self.abilities().allows_faith_unit(key, unit)
            || unit.is_some_and(|unit| {
                crate::ordinary_content::faith_unit_purchase_allowed(
                    unit,
                    || {
                        {
                            // Ordinary trainable units in Monumentality's land civilian class.
                            (self.monumentality() || self.policies().faith_civilian)
                                && self.monumentality_unit(key).is_some()
                        }
                    },
                    || {
                        *self.land_faith_purchase.get_or_init(|| {
                            crate::ordinary_content::has_land_faith_purchase(
                                self.rules, self.game, self.actor,
                            )
                        })
                    },
                )
            })
    }

    fn allows_faith_building(&self, key: BuildingKind, building: Option<&BuildingDef>) -> bool {
        self.abilities().allows_faith_building(key, building)
            || building.is_some_and(|building| {
                crate::ordinary_content::faith_building_purchase_allowed(building, || {
                    self.policies().faith_entertainment
                }) || crate::diplomacy::citystate_faith_building_purchase(
                    self.game,
                    self.actor,
                    building.district,
                )
            })
    }

    fn for_city(&self, city: CityId) -> Option<CityPurchaseQuotes<'_, 'a>> {
        self.player?;
        let c = self
            .game
            .cities
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        Some(CityPurchaseQuotes::new(self, city, c))
    }

    fn cost(&self, city: CityId, item: &Production, faith: bool) -> Option<i32> {
        self.for_city(city)?.cost(item, faith)
    }

    fn monumentality(&self) -> bool {
        crate::environment::golden_dedication(
            self.game,
            self.actor,
            crate::environment::Dedication::Monumentality,
        )
    }

    fn monumentality_unit(&self, kind: UnitKind) -> Option<UnitKind> {
        [
            UnitKind::Builder,
            UnitKind::Settler,
            UnitKind::Trader,
            UnitKind::Archaeologist,
        ]
        .into_iter()
        .find(|base| civilization::is_kind(self.rules, ContentKind::Unit, kind, *base))
    }

    fn monumentality_discount(&self, kind: UnitKind) -> i32 {
        if self.monumentality()
            && matches!(
                self.monumentality_unit(kind),
                Some(UnitKind::Builder | UnitKind::Settler)
            )
        {
            30
        } else {
            0
        }
    }

    fn stock_faith_unit_terms(
        &self,
        city: Option<&CityPurchaseQuotes<'_, 'a>>,
        kind: UnitKind,
        unit: &UnitDef,
        production: i64,
        additional_discount: i32,
    ) -> UnitPurchaseTerms {
        let city_discount = city.map_or(0, |city| {
            100 - city.city_percent() + city.land_military_discount(unit)
        });
        let builder_discount = if kind == UnitKind::Builder {
            self.policies().builder_percent().saturating_neg()
        } else {
            0
        };
        let discount = city_discount
            .saturating_add(self.government_discount(true))
            .saturating_add(self.monumentality_discount(kind))
            .saturating_add(builder_discount)
            .saturating_add(additional_discount)
            .saturating_sub(self.policies().flower_power_percent(kind));
        let military = unit.formation_class() != FormationClass::Civilian;
        UnitPurchaseTerms::StockFaith {
            terms: StockUnitPurchaseTerms {
                unit_production: production,
                facility_discount_percent: city
                    .filter(|_| {
                        uses_stock_formations(self.rules, unit)
                            || uses_stock_nihang_basis(self.rules, kind, unit)
                    })
                    .map_or(0, |city| city.formation_discount_percent(unit.domain)),
                mercenary_companies: if military {
                    *self
                        .mercenary_companies
                        .get_or_init(|| MercenaryCompanies::active(self.game))
                } else {
                    None
                },
            },
            discount,
        }
    }
}

pub(crate) fn stock_special_faith_unit_cost(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: Option<CityId>,
    kind: UnitKind,
    additional_discount: i32,
) -> Option<i32> {
    let quotes = PurchaseQuotes::new(rules, game, actor);
    let city_quotes = match city {
        Some(city) => Some(quotes.for_city(city)?),
        None => None,
    };
    let unit = rules.units.get(kind)?;
    let terms = quotes.stock_faith_unit_terms(
        city_quotes.as_ref(),
        kind,
        unit,
        stock_unit_production(rules, game, actor, kind, unit.cost),
        additional_discount,
    );
    Some(terms.cost(&UnitOrder::from(kind), quotes.speed))
}

enum UnitPurchaseTerms {
    Fixed(i32),
    StockGold {
        terms: StockUnitPurchaseTerms,
        percent: i32,
    },
    StockFaith {
        terms: StockUnitPurchaseTerms,
        discount: i32,
    },
    Formation {
        base: i32,
        percent: i32,
        academy_discount: bool,
        stock_formation: Option<StockUnitPurchaseTerms>,
    },
}

#[derive(Clone, Copy)]
struct StockUnitPurchaseTerms {
    unit_production: i64,
    facility_discount_percent: i32,
    mercenary_companies: Option<MercenaryCompanies>,
}

impl StockUnitPurchaseTerms {
    fn basis(self, order: &UnitOrder, speed: u32) -> ProductionBasis {
        ProductionBasis::new(
            self.unit_production,
            speed,
            order.formation,
            self.facility_discount_percent,
        )
    }

    fn cost(self, order: &UnitOrder, speed: u32, percent: i32) -> i32 {
        self.basis(order, speed)
            .gold_purchase(percent, self.mercenary_companies)
    }
}

impl UnitPurchaseTerms {
    fn cost(&self, order: &UnitOrder, speed: u32) -> i32 {
        match *self {
            Self::Fixed(cost) => cost,
            Self::StockGold { terms, percent } => terms.cost(order, speed, percent),
            Self::StockFaith { terms, discount } => terms
                .basis(order, speed)
                .faith_purchase(discount, terms.mercenary_companies),
            Self::Formation {
                base,
                percent,
                academy_discount,
                stock_formation,
            } => {
                if let Some(stock) = stock_formation
                    && order.formation != UnitFormation::Single
                {
                    return stock.cost(order, speed, percent);
                }
                let base = crate::formation_production::purchase_cost(base, order);
                let retained = formation_purchase_retained(order, academy_discount);
                ordinary_purchase_cost(base, percent, retained, speed)
            }
        }
    }
}

fn formation_purchase_retained(order: &UnitOrder, academy_discount: bool) -> i32 {
    if academy_discount && order.formation != UnitFormation::Single {
        crate::formation_production::MILITARY_ACADEMY_RETAINED_PERCENT
    } else {
        100
    }
}

fn ordinary_purchase_cost(base: i32, percent: i32, retained: i32, speed: u32) -> i32 {
    // Ordinary definitions use Standard-speed prices. Scale after the purchase
    // modifier and formation calculations have rounded.
    let cost = (i128::from(base) * i128::from(percent) * i128::from(retained) / 10_000)
        .clamp(0, i128::from(i32::MAX)) as i64;
    (cost * i64::from(speed) / 100).clamp(0, i64::from(i32::MAX)) as i32
}

struct CityPurchaseQuotes<'q, 'a> {
    owner: &'q PurchaseQuotes<'a>,
    id: CityId,
    has_follower_entries: bool,
    city_percent: OnceCell<i32>,
    land_military_discount: OnceCell<i32>,
    military_academy: OnceCell<bool>,
    strategic_retained_percent: OnceCell<i32>,
    seaport: OnceCell<bool>,
    ikanda: OnceCell<bool>,
}

impl<'q, 'a> CityPurchaseQuotes<'q, 'a> {
    fn new(owner: &'q PurchaseQuotes<'a>, id: CityId, city: &City) -> Self {
        Self {
            owner,
            id,
            has_follower_entries: !city.religion_followers.is_empty(),
            city_percent: OnceCell::new(),
            land_military_discount: OnceCell::new(),
            military_academy: OnceCell::new(),
            strategic_retained_percent: OnceCell::new(),
            seaport: OnceCell::new(),
            ikanda: OnceCell::new(),
        }
    }

    fn has_military_academy(&self) -> bool {
        *self.military_academy.get_or_init(|| {
            crate::formation_production::has_formation_discount_building(
                self.owner.rules,
                self.owner.game,
                self.id,
                Domain::Land,
            )
        })
    }

    fn has_seaport(&self) -> bool {
        *self.seaport.get_or_init(|| {
            crate::formation_production::has_formation_discount_building(
                self.owner.rules,
                self.owner.game,
                self.id,
                Domain::Sea,
            )
        })
    }

    fn has_ikanda(&self) -> bool {
        *self.ikanda.get_or_init(|| {
            crate::formation_production::has_ikanda_formation_discount(
                self.owner.rules,
                self.owner.game,
                self.id,
            )
        })
    }

    fn resource_terms(
        &self,
        needs_seaport: bool,
    ) -> crate::formation_production::CityResourceTerms {
        crate::formation_production::CityResourceTerms {
            retained_percent: *self.strategic_retained_percent.get_or_init(|| {
                crate::unit_economy::adapter::acquisition_retained_percent(self.owner.game, self.id)
            }),
            has_military_academy: self.has_military_academy(),
            has_seaport: needs_seaport && self.has_seaport(),
            has_ikanda: self.has_ikanda(),
        }
    }

    fn formation_discount_percent(&self, domain: Domain) -> i32 {
        use crate::formation_production::facility_discount_percent;
        match domain {
            Domain::Land => {
                facility_discount_percent(self.has_military_academy(), self.has_ikanda())
            }
            Domain::Sea => facility_discount_percent(self.has_seaport(), false),
            Domain::Air => 0,
        }
    }

    fn academy_gold_discount(&self, unit: Option<&UnitDef>, faith: bool) -> bool {
        !faith
            && unit.is_some_and(|unit| unit.domain == Domain::Land)
            && self.has_military_academy()
    }

    fn city_percent(&self) -> i32 {
        if self.owner.player.is_none() {
            return 100;
        }
        *self.city_percent.get_or_init(|| {
            crate::civilization::complete::city_purchase_percent(self.owner.game, self.id)
        })
    }

    fn non_unit_percent(&self, building: Option<BuildingKind>, faith: bool) -> i32 {
        let owner = self.owner;
        let worship = if faith {
            building.and_then(|kind| owner.abilities().worship_purchase_percent(kind))
        } else {
            None
        };
        let base = worship.unwrap_or_else(|| self.city_percent());
        (base - owner.government_discount(faith)).max(0)
    }

    fn unit_percent(&self, kind: UnitKind, unit: Option<&UnitDef>, faith: bool) -> i32 {
        let owner = self.owner;
        let base = self.city_percent();
        let discount = unit.map_or(0, |unit| self.land_military_discount(unit));
        let builder_percent = if kind == UnitKind::Builder {
            owner.policies().builder_percent()
        } else {
            0
        };
        let percent = (base - discount + builder_percent - owner.government_discount(faith))
            .saturating_add(owner.policies().flower_power_percent(kind))
            .max(0);
        let policy_cost = if crate::ordinary_content::land_unit_cost_applies(kind, unit) {
            owner.policies().land_unit_percent()
        } else {
            0
        };
        apply_percent(percent, policy_cost)
    }

    fn land_military_discount(&self, unit: &UnitDef) -> i32 {
        if unit.domain == Domain::Land
            && !matches!(unit.class, UnitClass::Civilian | UnitClass::Religious)
        {
            *self.land_military_discount.get_or_init(|| {
                crate::diplomacy::citystate_unit_purchase_discount(self.owner.game, self.id)
            })
        } else {
            0
        }
    }

    fn stock_gold_formation_terms(
        &self,
        unit_production: i64,
        domain: Domain,
    ) -> StockUnitPurchaseTerms {
        StockUnitPurchaseTerms {
            unit_production,
            facility_discount_percent: self.formation_discount_percent(domain),
            mercenary_companies: *self
                .owner
                .mercenary_companies
                .get_or_init(|| MercenaryCompanies::active(self.owner.game)),
        }
    }

    fn unit_terms(
        &self,
        kind: UnitKind,
        unit: Option<&UnitDef>,
        faith: bool,
    ) -> Option<UnitPurchaseTerms> {
        let owner = self.owner;
        let (rules, game, actor) = (owner.rules, owner.game, owner.actor);
        if faith {
            match kind {
                UnitKind::Naturalist => {
                    return crate::culture::naturalist_cost_in_city(rules, game, actor, self.id)
                        .map(UnitPurchaseTerms::Fixed);
                }
                UnitKind::RockBand => {
                    return crate::rock_bands::purchase_cost_in_city(rules, game, actor, self.id)
                        .map(UnitPurchaseTerms::Fixed);
                }
                _ => {}
            }
        }
        let unit = unit?;
        if uses_stock_nihang_basis(rules, kind, unit) {
            return faith.then(|| {
                owner.stock_faith_unit_terms(
                    Some(self),
                    kind,
                    unit,
                    i64::from(research_scaled_unit_production(
                        unit.cost,
                        owner.research_progress_percent(),
                    )),
                    0,
                )
            });
        }
        if faith && (unit.class == UnitClass::Religious || kind == UnitKind::WarriorMonk) {
            return crate::religion::purchase_cost(rules, game, self.id, kind)
                .map(UnitPurchaseTerms::Fixed);
        }
        if faith {
            let allowed = unit.faith_cost > 0 || owner.allows_faith_unit(kind, Some(unit));
            return allowed.then(|| {
                owner.stock_faith_unit_terms(
                    Some(self),
                    kind,
                    unit,
                    stock_unit_production(rules, game, actor, kind, unit.cost),
                    0,
                )
            });
        }
        if !faith && has_stock_unit_progression(kind) {
            return (unit.gold_cost > 0).then(|| UnitPurchaseTerms::StockGold {
                terms: StockUnitPurchaseTerms {
                    unit_production: stock_unit_production(rules, game, actor, kind, unit.cost),
                    facility_discount_percent: 0,
                    mercenary_companies: None,
                },
                percent: self
                    .unit_percent(kind, Some(unit), false)
                    .saturating_sub(owner.monumentality_discount(kind)),
            });
        }
        let mut base =
            crate::environment::purchase_cost(game, actor, unit, faith).or_else(|| {
                (faith && owner.allows_faith_unit(kind, Some(unit)))
                    .then(|| unit.cost.saturating_mul(2))
            })?;
        if !matches!(
            unit.class,
            UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
        ) {
            base = apply_percent(base, owner.military_percent(faith));
        }
        Some(UnitPurchaseTerms::Formation {
            base,
            percent: self.unit_percent(kind, Some(unit), faith),
            academy_discount: self.academy_gold_discount(Some(unit), faith),
            stock_formation: uses_stock_formations(rules, unit)
                .then(|| self.stock_gold_formation_terms(i64::from(unit.cost), unit.domain)),
        })
    }

    fn building_cost(
        &self,
        kind: BuildingKind,
        building: &BuildingDef,
        faith: bool,
    ) -> Option<i32> {
        let owner = self.owner;
        let (rules, game, actor) = (owner.rules, owner.game, owner.actor);
        let cost = if faith {
            let belief_allows_purchase = self.has_follower_entries
                && crate::religion::allows_building_faith_purchase(rules, game, self.id, kind);
            if !belief_allows_purchase && !owner.allows_faith_building(kind, Some(building)) {
                return None;
            }
            let discount = crate::diplomacy::citystate_building_faith_discount(game, actor, kind);
            {
                let worship =
                    crate::religion::righteousness_worship_discount(rules, game, self.id, kind);
                let discount = (100 - self.city_percent())
                    .saturating_add(worship)
                    .saturating_add(owner.government_discount(true))
                    .saturating_add(discount);
                return Some(building_faith_purchase(
                    building.cost,
                    owner.speed,
                    discount,
                ));
            }
        } else if building.gold_cost > 0 {
            building.gold_cost
        } else {
            return None;
        };
        Some(ordinary_purchase_cost(
            cost,
            self.non_unit_percent(Some(kind), faith),
            100,
            owner.speed,
        ))
    }

    fn cost(&self, item: &Production, faith: bool) -> Option<i32> {
        let owner = self.owner;
        let (rules, game) = (owner.rules, owner.game);
        match item {
            Production::Unit(order) => Some(
                self.unit_terms(order.kind, rules.units.get(order.kind), faith)?
                    .cost(order, owner.speed),
            ),
            Production::Building(kind) => {
                self.building_cost(*kind, rules.buildings.get(*kind)?, faith)
            }
            Production::District { .. } => {
                let currency = if faith {
                    Currency::Faith
                } else {
                    Currency::Gold
                };
                construction::truth_district_purchase_cost(rules, game, self.id, item, currency)
            }
            _ => None,
        }
    }
}

/// Amenities from the owner's available luxury types, allocated by city need.
pub fn luxury_amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(requested) = game.cities.get(city) else {
        return 0;
    };
    if let Some(allocated) =
        crate::resources::settled_luxury_amenities(rules, game, requested.owner, city)
    {
        return allocated;
    }
    let amenities = CityAmenities::new(rules, game, requested.owner);
    let allocation = allocate_luxuries(
        rules,
        game,
        requested.owner,
        &amenities.regional,
        |id, city, inputs| {
            non_luxury_amenities(rules, game, id, city, &amenities.powered, inputs, None)
        },
    );
    let allocated = allocation
        .cities
        .iter()
        .find(|entry| entry.id == city)
        .map_or(0, |entry| entry.allocated);
    allocation.universal.saturating_add(allocated)
}

struct CityAmenities<'a> {
    powered: PoweredBuildingAmenities<'a>,
    regional: RegionalBuildingAmenities<'a>,
}

impl<'a> CityAmenities<'a> {
    fn new(rules: &'a Ruleset, game: &'a Game, owner: PlayerId) -> Self {
        Self {
            powered: PoweredBuildingAmenities::new(rules, game, owner),
            regional: RegionalBuildingAmenities::new(rules, game, owner),
        }
    }
}

fn city_amenities_with_luxuries(
    rules: &Ruleset,
    game: &Game,
    id: CityId,
    city: &City,
    amenities: &CityAmenities<'_>,
    luxuries: Option<&OnceCell<LuxuryAllocation>>,
    policies: Option<&ActivePolicySources<'_>>,
    balance: impl Fn(&PoweredBuildingAmenities<'_>, CityAmenityInputs) -> AmenityBalance,
) -> i32 {
    let powered = &amenities.powered;
    if let Some(allocated) = crate::resources::settled_luxury_amenities(rules, game, city.owner, id)
    {
        return balance(
            powered,
            CityAmenityInputs {
                war_weariness: crate::diplomacy::war_weariness_city_amenities(game, id),
                regional_buildings: luxuries
                    .is_some()
                    .then(|| amenities.regional.for_city(id, city.plot)),
            },
        )
        .with_luxuries(allocated);
    }
    let build = || {
        allocate_luxuries(
            rules,
            game,
            city.owner,
            &amenities.regional,
            |candidate, city, inputs| {
                if candidate == id {
                    balance(powered, inputs)
                } else {
                    non_luxury_amenities(rules, game, candidate, city, powered, inputs, policies)
                }
            },
        )
    };
    let standalone;
    let (allocation, entry) = if let Some(luxuries) = luxuries {
        let allocation = luxuries.get_or_init(|| {
            let mut allocation = build();
            allocation.cities.sort_unstable_by_key(|entry| entry.id);
            allocation
        });
        let entry = allocation
            .cities
            .binary_search_by_key(&id, |entry| entry.id);
        (
            allocation,
            entry.ok().map(|index| &allocation.cities[index]),
        )
    } else {
        standalone = build();
        (
            &standalone,
            standalone.cities.iter().find(|entry| entry.id == id),
        )
    };
    if let Some(entry) = entry {
        entry
            .balance
            .with_luxuries(allocation.universal.saturating_add(entry.allocated))
    } else {
        // Universal allocations never need to collect owner-wide balances.
        let regional_buildings = luxuries
            .is_some()
            .then(|| amenities.regional.for_city(id, city.plot));
        balance(
            powered,
            CityAmenityInputs {
                war_weariness: crate::diplomacy::war_weariness_city_amenities(game, id),
                regional_buildings,
            },
        )
        .with_luxuries(allocation.universal)
    }
}

#[derive(Default)]
struct LuxuryAllocation {
    universal: i32,
    cities: Vec<CityLuxuryAllocation>,
}

struct CityLuxuryAllocation {
    id: CityId,
    balance: AmenityBalance,
    score: i64,
    allocated: i32,
}

fn allocate_luxuries(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    regional: &RegionalBuildingAmenities<'_>,
    mut balance: impl FnMut(CityId, &City, CityAmenityInputs) -> AmenityBalance,
) -> LuxuryAllocation {
    let mut resources = crate::resources::luxury_availability_balances(rules, game, owner);
    for key in crate::diplomacy::amenity_resource_keys(rules, game, owner) {
        if !resources.contains_key(key) {
            resources.insert(key, 1);
        }
    }
    let awards = luxury_awards(rules, game, &resources, &ResourceBalances::default());
    let mut allocation = LuxuryAllocation::default();
    if awards.is_empty() {
        return allocation;
    }
    let city_count = game.cities.iter().filter(|(_, c)| c.owner == owner).count();
    if city_count == 0 {
        return allocation;
    }
    let count = city_count as u64;
    for award in awards {
        let points = award.assigned_points(count);
        let full_passes = i32::try_from(points / count).unwrap_or(i32::MAX);
        allocation.universal = allocation.universal.saturating_add(full_passes);
        let recipients = (points % count) as usize;
        if recipients == 0 {
            continue;
        }
        // Calculate non-luxury balances only when cities compete for a resource.
        if allocation.cities.is_empty() {
            allocation.cities.reserve_exact(city_count);
            allocation
                .cities
                .extend(ordered_luxury_cities(game, owner).map(|(id, city)| {
                    let balance = balance(
                        id,
                        city,
                        CityAmenityInputs {
                            war_weariness: crate::diplomacy::war_weariness_city_amenities(game, id),
                            regional_buildings: Some(regional.for_city(id, city.plot)),
                        },
                    );
                    CityLuxuryAllocation {
                        id,
                        score: i64::from(balance.allocation_score()),
                        balance,
                        allocated: 0,
                    }
                }));
        }
        // Score ties retain the ordering from the previous resource's allocation.
        allocation.cities.sort_by_key(|city| city.score);
        for city in &mut allocation.cities[..recipients] {
            city.score += 1;
            city.allocated = city.allocated.saturating_add(1);
        }
    }
    allocation
}

struct LuxuryAward {
    key: ResourceKind,
    points: u64,
    order: u32,
    wraps: bool,
}

impl LuxuryAward {
    fn assigned_points(&self, cities: u64) -> u64 {
        // Luxury Policy permits extra copies to wrap around the same sorted city list.
        if self.wraps {
            self.points
        } else {
            self.points.min(cities)
        }
    }
}

fn luxury_awards(
    rules: &Ruleset,
    game: &Game,
    resources: &ResourceBalances,
    extra_eligible: &ResourceBalances,
) -> Vec<LuxuryAward> {
    let mut awards: Vec<_> = resources
        .iter()
        .filter_map(|(key, &count)| {
            let definition = rules.resources.get(key)?;
            let capacity = match definition.class {
                // Buenos Aires treats each owned bonus type as a one-city grant.
                ResourceClass::Bonus => 1,
                _ => u64::from(definition.amenity_cities),
            };
            let copies =
                1_i32.saturating_add(crate::congress::luxury_amenity_delta(game, key, count));
            let extra = if extra_eligible.contains_key(key) {
                2
            } else {
                0
            };
            (capacity > 0 && copies > 0).then(|| LuxuryAward {
                key,
                points: capacity * copies.max(0) as u64 + extra,
                order: definition.amenity_order.unwrap_or(u32::MAX),
                wraps: copies > 1,
            })
        })
        .collect();
    awards.sort_by_key(|award| (std::cmp::Reverse(award.points), award.order));
    awards
}

pub(crate) fn ordered_luxury_cities(
    game: &Game,
    owner: PlayerId,
) -> impl Iterator<Item = (CityId, &City)> {
    let listed = game
        .players
        .get(owner)
        .into_iter()
        .flat_map(|player| &player.cities)
        .filter_map(move |&id| Some((id, game.cities.get(id).filter(|city| city.owner == owner)?)));
    // Live cities omitted from the owner list still participate, after listed cities.
    let mut seen = BTreeSet::new();
    listed
        .chain(
            game.cities
                .iter()
                .filter(move |(_, city)| city.owner == owner),
        )
        .filter(move |(id, _)| seen.insert(*id))
}

pub(crate) fn allocate_stock_luxuries(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    city_loss: Option<&crate::resources::CityLuxuryLoss>,
) -> crate::resources::CityLuxuryAwards {
    let mut allocation = crate::resources::CityLuxuryAwards::new();
    let Some(player) = game
        .players
        .get(owner)
        .filter(|player| player.alive && !player.cities.is_empty())
    else {
        return allocation;
    };
    let (mut owned, mut resources) = crate::resources::luxury_supply(rules, game, owner);
    if crate::diplomacy::has_suzerain_ability(
        game,
        owner,
        crate::diplomacy::SuzerainAbility::Zanzibar,
    ) {
        for key in [ResourceKind::Cinnamon, ResourceKind::Cloves] {
            let amount = resources.amount_mut(key);
            *amount = amount.saturating_add(1);
        }
    }
    for (key, copies) in crate::diplomacy::city_state_luxury_imports(rules, game, owner) {
        let count = resources.amount_mut(key);
        *count = count.saturating_add(copies);
    }
    // An import can qualify independently of the signed domestic supply. Only
    // Luxury Policy uses the signed total to scale the available Amenities.
    for (key, &copies) in owned.iter() {
        if copies > 0 || resources.contains_key(key) {
            let count = resources.amount_mut(key);
            *count = count.saturating_add(copies);
        }
    }
    owned.retain(|_, copies| *copies > 0);
    for key in crate::diplomacy::bonus_amenity_resource_keys(rules, game, owner) {
        resources.insert(key, 1);
    }
    if !crate::civilization::traits::has(
        rules,
        player,
        crate::civilization::traits::Trait::GiftsTlatoani,
    ) {
        owned.clear();
    }
    let awards = luxury_awards(rules, game, &resources, &owned);
    if awards.is_empty() {
        return allocation;
    }
    let roster = city_loss.map_or(player.cities.as_slice(), |loss| loss.roster.as_slice());
    let mut cities: Vec<_> = roster
        .iter()
        .filter_map(|&id| {
            if let Some(loss) = city_loss.filter(|loss| loss.city == id) {
                return Some((id, None, loss.rank));
            }
            game.cities
                .get(id)
                .filter(|city| city.owner == owner)
                .map(|city| (id, Some(city), 0_i64))
        })
        .collect();
    let count = cities.len() as u64;
    if count == 0 {
        return allocation;
    }
    if awards
        .iter()
        .any(|award| award.assigned_points(count) % count > 0)
    {
        let amenities = CityAmenities::new(rules, game, owner);
        for (id, city, score) in &mut cities {
            if let Some(city) = city {
                *score = luxury_rank(rules, game, *id, city, &amenities);
            }
        }
    }
    for award in awards {
        cities.sort_by_key(|&(_, _, score)| score);
        let points = award.assigned_points(count);
        let passes = points / count;
        let remaining = points % count;
        for (index, (id, _, score)) in cities.iter_mut().enumerate() {
            let assigned = passes + u64::from((index as u64) < remaining);
            if assigned > 0 {
                let assigned = i32::try_from(assigned).unwrap_or(i32::MAX);
                *score += i64::from(assigned);
                allocation
                    .entry(*id)
                    .or_default()
                    .insert(award.key, assigned);
            }
        }
    }
    allocation
}

pub(crate) fn stock_city_luxury_rank(rules: &Ruleset, game: &Game, id: CityId, city: &City) -> i64 {
    luxury_rank(
        rules,
        game,
        id,
        city,
        &CityAmenities::new(rules, game, city.owner),
    )
}

fn luxury_rank(
    rules: &Ruleset,
    game: &Game,
    id: CityId,
    city: &City,
    amenities: &CityAmenities<'_>,
) -> i64 {
    let balance = non_luxury_amenities(
        rules,
        game,
        id,
        city,
        &amenities.powered,
        CityAmenityInputs {
            war_weariness: crate::diplomacy::war_weariness_city_amenities(game, id),
            regional_buildings: Some(amenities.regional.for_city(id, city.plot)),
        },
        None,
    );
    i64::from(balance.with_luxuries(0)) - i64::from(balance.local_luxuries)
}

/// Contextual eligibility; generated Future Era prerequisites are authoritative.
pub fn can_research(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    key: &crate::research::ResearchKey,
    civic: bool,
) -> bool {
    game.players.get(owner).is_some_and(|p| {
        crate::research::ResearchKind::from_civic(civic).available(rules, game, p, key)
    })
}

pub(crate) use construction::truth_can_construct_building;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        environment,
        hex::Board,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn floodplains_food_depends_on_terrain() {
        for (terrain, feature, food_bonus) in [
            (Terrain::Desert, Feature::Floodplains, 200),
            (Terrain::Grassland, Feature::Floodplains, 0),
            (Terrain::Plains, Feature::Floodplains, 0),
            (Terrain::Plains, Feature::Rainforest, 100),
            (Terrain::Grassland, Feature::Marsh, 100),
        ] {
            let mut plot = Plot {
                terrain,
                ..Plot::default()
            };
            let mut expected = terrain_feature_yields(&plot);
            expected.food += food_bonus;
            plot.feature = Some(feature);
            assert_eq!(
                terrain_feature_yields(&plot),
                expected,
                "{terrain:?} {feature:?}"
            );
        }
    }

    #[test]
    fn oasis_and_geothermal_yields_add_to_terrain() {
        let mut plot = Plot {
            terrain: Terrain::Desert,
            feature: Some(Feature::Oasis),
            ..Plot::default()
        };
        assert_eq!(
            terrain_feature_yields(&plot),
            Yields {
                food: 300,
                gold: 100,
                ..Yields::ZERO
            }
        );

        plot.terrain = Terrain::Plains;
        assert_eq!(
            terrain_feature_yields(&plot),
            Yields {
                food: 400,
                production: 100,
                gold: 100,
                ..Yields::ZERO
            }
        );

        plot.feature = Some(Feature::Geothermal);
        assert_eq!(
            terrain_feature_yields(&plot),
            Yields {
                food: 100,
                production: 100,
                science: 100,
                ..Yields::ZERO
            }
        );
    }

    #[test]
    fn stock_live_allowance_uses_each_projected_surface() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let owner = game.active_player;
        let land = PlotId(0);
        let coast = PlotId(1);
        game.board = Board::new(2, 2, false, Plot::default());
        game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
        let player = game.players.get_mut(owner).unwrap();
        player
            .known_plots
            .insert(land, game.board.get(land).unwrap().clone());
        player
            .known_plots
            .insert(coast, game.board.get(coast).unwrap().clone());
        player.technologies.insert(TechnologyId::SteamPower);
        player.modifiers.push(Modifier {
            target: Target::Unit,
            condition: crate::modifier::Condition::Terrain(Terrain::Coast),
            effect: Effect::Movement(1),
        });
        let unit = Unit {
            owner,
            kind: UnitKind::Warrior,
            plot: land,
            training_movement_bonus: 2,
            ..Unit::default()
        };
        let id = game.units.insert(unit.clone());
        for (plot, embarked, expected) in [(land, false, 4), (coast, true, 7), (land, false, 4)] {
            assert_eq!(
                personal_movement_on_surface(
                    &rules,
                    &game,
                    id,
                    &unit,
                    (plot, game.board.get(plot).unwrap(), 0),
                    embarked,
                ),
                Some(crate::MovementPoints::from_whole(expected))
            );
        }
    }

    #[test]
    fn tile_workability_resolves_mountain_ability_only_when_needed() {
        let rules = Ruleset::default();
        let owner = PlayerId(0);
        let mut tile = Plot {
            owner: Some(owner),
            terrain: Terrain::Grassland,
            ..Plot::default()
        };
        assert!(workable_plot_with_mountain_check(
            &rules,
            owner,
            &tile,
            || { panic!("ordinary land needs no mountain ability") }
        ));
        tile.terrain = Terrain::Mountain;
        assert!(!workable_plot_with_mountain_check(
            &rules,
            owner,
            &tile,
            || false
        ));
        assert!(workable_plot_with_mountain_check(
            &rules,
            owner,
            &tile,
            || true
        ));
    }

    #[test]
    fn tile_hazards_and_ice_preserve_worked_and_flight_yields() {
        use crate::{engine::Simulator, production::ConstructionStatus};
        use std::sync::Arc;

        let mut rules = Ruleset::stock();
        rules
            .improvements
            .get_mut(ImprovementKind::Farm)
            .unwrap()
            .yields = Yields {
            culture: 125,
            ..Yields::ZERO
        };
        let iron = rules.resources.get_mut(ResourceKind::Iron).unwrap();
        iron.yields.science = 300;
        iron.reveal_technology = Some(TechnologyId::BronzeWorking);
        rules
            .civilizations
            .get_mut(CivilizationKind::Rome)
            .unwrap()
            .abilities
            .push(civilization::Ability::TerrainYields {
                terrain: Terrain::Tundra,
                yields: Yields {
                    gold: 75,
                    ..Yields::ZERO
                },
            });
        rules
            .leaders
            .get_mut(LeaderKind::Trajan)
            .unwrap()
            .abilities
            .push(civilization::Ability::Rule(
                civilization::traits::Trait::LastBestWest,
            ));
        let rules = Arc::new(rules);
        let mut game = new_game(
            &rules,
            GameConfig {
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.board = Board::new(4, 3, false, Plot::default());
        game.systems.geography.wonders.clear();
        game.systems.environment.hazards.clear();
        let actor = game.active_player;
        let player = game.players.get_mut(actor).unwrap();
        player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        player.leader = Some(LeaderKind::Trajan);
        player.technologies.remove(&TechnologyId::BronzeWorking);

        let (center, plot, line) = (PlotId(0), PlotId(1), PlotId(2));
        let city = game.cities.insert(City {
            owner: actor,
            founder: actor,
            plot: center,
            territory: [center, plot].into(),
            ..City::default()
        });
        game.players.get_mut(actor).unwrap().cities.push(city);
        let district = game.districts.insert(District {
            city,
            plot: center,
            kind: DistrictKind::CityCenter,
            construction: ConstructionStatus::Complete,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        let center_tile = game.board.get_mut(center).unwrap();
        center_tile.owner = Some(actor);
        center_tile.city = Some(city);
        center_tile.district = Some(district);
        let worked = game.board.get_mut(plot).unwrap();
        worked.owner = Some(actor);
        worked.resource = Some(ResourceKind::Iron);
        worked.improvement = Some(Improvement {
            kind: ImprovementKind::Farm,
            pillaged: false,
        });
        game.board.get_mut(line).unwrap().improvement = Some(Improvement {
            kind: ImprovementKind::NazcaLine,
            pillaged: false,
        });

        let yields = |game: &Game| {
            [
                tile_yields(&rules, game, plot),
                tile_yields_for_actor(&rules, game, actor, plot),
                worked_plot_yields(&rules, game, city, plot),
                flight_plot_yields(&rules, game, city, plot),
            ]
        };
        let ranked_yields = |game: &Game| {
            worked_plot_yields_for_city(&rules, game, city, game.cities.get(city).unwrap(), None)(
                plot,
            )
        };
        let assert_modes = |game: &Game, expected: [Yields; 4]| {
            assert_eq!(yields(game), expected);
            assert_eq!(ranked_yields(game), expected[2]);
            let mut managed = Simulator {
                rules: Arc::clone(&rules),
                game: game.clone(),
            };
            let session = managed.decision_session();
            assert_eq!(yields(session.game()), expected);
            assert_eq!(ranked_yields(session.game()), expected[2]);
        };

        let unflooded = yields(&game);
        assert_eq!(unflooded[0].science, 300);
        assert_eq!(unflooded[1].science, 0);
        assert!(unflooded[2].food > 0);
        assert_eq!((unflooded[3].food, unflooded[3].culture), (0, 125));
        assert_modes(&game, unflooded);
        game.systems.environment.hazards.insert(
            plot,
            environment::HazardMetadata {
                lowland: Some(1),
                flooded: true,
                ..Default::default()
            },
        );
        assert_modes(&game, [Yields::ZERO; 4]);
        game.districts
            .get_mut(district)
            .unwrap()
            .buildings
            .install(BuildingKind::FloodBarrier);
        assert_modes(&game, unflooded);

        game.systems.air.fallout.insert(plot, game.turn + 1);
        assert_modes(&game, [Yields::ZERO; 4]);
        game.systems.air.fallout.insert(plot, game.turn);
        assert_modes(&game, unflooded);

        let worked = game.board.get_mut(plot).unwrap();
        worked.feature = Some(Feature::Ice);
        worked.terrain = Terrain::Coast;
        worked.resource = None;
        let neighboring_nazca = Yields {
            faith: 100,
            ..Yields::ZERO
        };
        assert_modes(
            &game,
            [
                Yields::ZERO,
                Yields::ZERO,
                neighboring_nazca,
                neighboring_nazca,
            ],
        );

        let worked = game.board.get_mut(plot).unwrap();
        worked.feature = None;
        worked.terrain = Terrain::Tundra;
        let authored = yields(&game);
        assert_eq!((authored[2].food, authored[2].gold), (300, 75));
        assert_modes(&game, authored);
    }

    #[test]
    fn district_upkeep_is_per_operational_type_per_city() {
        let mut rules = Ruleset::stock();
        rules
            .buildings
            .get_mut(BuildingKind::Library)
            .unwrap()
            .maintenance = 175;
        let mut game = new_game(
            &rules,
            GameConfig {
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let owner = game.active_player;
        let city = |game: &mut Game| {
            let id = game.cities.insert(City {
                owner,
                ..City::default()
            });
            game.players.get_mut(owner).unwrap().cities.push(id);
            id
        };
        let first = city(&mut game);
        let second = city(&mut game);
        let district = |game: &mut Game, city, kind: DistrictKind, pillaged, construction| {
            let id = game.districts.insert(District {
                city,
                kind,
                pillaged,
                construction,
                ..District::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(id);
            id
        };
        use crate::production::ConstructionStatus::{Complete, Placed};
        district(&mut game, first, DistrictKind::Campus, true, Complete);
        district(&mut game, first, DistrictKind::Campus, false, Placed);
        let active = district(&mut game, first, DistrictKind::Campus, false, Complete);
        let duplicate = district(&mut game, first, DistrictKind::Campus, false, Complete);
        district(&mut game, first, DistrictKind::Seowon, false, Complete);
        district(&mut game, first, DistrictKind::HolySite, false, Placed);
        district(
            &mut game,
            first,
            DistrictKind::TheaterSquare,
            true,
            Complete,
        );
        district(
            &mut game,
            first,
            DistrictKind::CommercialHub,
            false,
            Complete,
        );
        district(&mut game, second, DistrictKind::Campus, false, Complete);
        for id in [active, duplicate] {
            game.districts
                .get_mut(id)
                .unwrap()
                .buildings
                .install(BuildingKind::Library);
        }

        let units = crate::unit_economy::total_gold_maintenance(&rules, &game, owner);
        let upkeep = |game: &Game| owner_gold_maintenance(&rules, game, owner) - units;
        assert_eq!(upkeep(&game), 300 + 350);
        game.districts.get_mut(active).unwrap().pillaged = true;
        assert_eq!(upkeep(&game), 300 + 350);
        game.districts.get_mut(duplicate).unwrap().pillaged = true;
        assert_eq!(upkeep(&game), 200 + 350);
    }

    #[test]
    fn competing_luxuries_use_war_weariness_and_regional_building_amenities() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.systems.luxury_amenities = None;
        game.board = Board::new(16, 8, false, Plot::default());
        let owner = game.active_player;
        let rival = game.players.ids().find(|&id| id != owner).unwrap();
        let add_city = |game: &mut Game, i: u32, city_owner| {
            let plot = PlotId(i + 1);
            let city = game.cities.insert(City {
                owner: city_owner,
                founder: if i.is_multiple_of(5) {
                    rival
                } else {
                    city_owner
                },
                plot,
                population: 2 + i % 4,
                territory: [plot].into(),
                ..City::default()
            });
            let tile = game.board.get_mut(plot).unwrap();
            tile.city = Some(city);
            tile.owner = Some(city_owner);
            city
        };
        let cities: Vec<_> = (0..16).map(|i| add_city(&mut game, i, owner)).collect();
        let foreign = add_city(&mut game, 16, rival);
        // Only current owners count, and an omitted city can be queried directly.
        let player = game.players.get_mut(owner).unwrap();
        player.cities = cities[1..].iter().rev().copied().collect();
        player.cities.extend([foreign, cities[5], CityId(u32::MAX)]);
        let host = cities[0];
        let entertainment = game.districts.insert(District {
            city: host,
            plot: PlotId(3),
            kind: DistrictKind::EntertainmentComplex,
            buildings: [BuildingKind::Zoo].into(),
            ..District::default()
        });
        game.cities
            .get_mut(host)
            .unwrap()
            .districts
            .push(entertainment);
        assert_eq!(
            crate::ordinary_content::ordinary_building_amenities(&rules, &game, cities[1]),
            1,
        );
        let capacity = rules.resources[ResourceKind::Diamonds].amenity_cities as usize;
        assert!((1..cities.len()).contains(&capacity));
        for losses in [
            &[][..],
            &[(cities[1], 2), (cities[4], 1)],
            &[(cities[3], 3), (cities[6], 2)],
        ] {
            game.systems.diplomacy.weariness_city_losses = losses.iter().copied().collect();
            let balances: BTreeMap<_, _> = cities
                .iter()
                .map(|&id| (id, amenities(&rules, &game, id)))
                .collect();
            let mut recipients: Vec<_> = cities[1..].iter().rev().copied().collect();
            recipients.push(cities[0]);
            recipients.sort_by_key(|id| balances[id]);
            game.players
                .get_mut(owner)
                .unwrap()
                .resources
                .insert(ResourceKind::Diamonds, 1);
            for (id, facts) in owner_city_yield_facts(&rules, &game, owner, &cities) {
                let luxury = i32::from(recipients[..capacity].contains(&id));
                let expected = balances[&id] + luxury;
                assert_eq!(luxury_amenities(&rules, &game, id), luxury);
                assert_eq!(amenities(&rules, &game, id), expected);
                assert_eq!(facts.happiness, HappinessLevel::from_amenities(expected));
                assert_eq!(facts.yields, city_yields(&rules, &game, id));
            }
            game.players
                .get_mut(owner)
                .unwrap()
                .resources
                .remove(ResourceKind::Diamonds);
        }
    }

    #[test]
    fn worked_plot_evaluator_applies_installed_stock_building_rules_per_plot() {
        use crate::production::ConstructionStatus;

        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(4, 3, false, Plot::default());
        game.systems.geography.wonders.clear();
        game.systems.environment.hazards.clear();
        let owner = game.active_player;
        let center = PlotId(5);
        let farm = PlotId(6);
        let pillaged_farm = PlotId(9);
        let city = game.cities.insert(City {
            owner,
            plot: center,
            territory: [center, farm, pillaged_farm].into(),
            ..City::default()
        });
        game.players.get_mut(owner).unwrap().cities.push(city);
        for (plot, pillaged) in [(farm, false), (pillaged_farm, true)] {
            let tile = game.board.get_mut(plot).unwrap();
            tile.owner = Some(owner);
            tile.terrain = Terrain::Grassland;
            tile.resource = Some(ResourceKind::Wheat);
            tile.improvement = Some(Improvement {
                kind: ImprovementKind::Farm,
                pillaged,
            });
        }
        let district = game.districts.insert(District {
            city,
            plot: center,
            kind: DistrictKind::CityCenter,
            construction: ConstructionStatus::Complete,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        let evaluate = |game: &Game| {
            let compose = worked_plot_yields_for_city(
                &rules,
                game,
                city,
                game.cities.get(city).unwrap(),
                None,
            );
            [pillaged_farm, farm].map(|plot| {
                let yields = compose(plot);
                assert_eq!(yields, worked_plot_yields(&rules, game, city, plot));
                yields.food
            })
        };
        let [pillaged_farm_food, farm_food] = evaluate(&game);

        let buildings = &mut game.districts.get_mut(district).unwrap().buildings;
        buildings.install(BuildingKind::WaterMill);
        assert_eq!(evaluate(&game), [pillaged_farm_food, farm_food + 100]);

        game.districts.get_mut(district).unwrap().pillaged = true;
        assert_eq!(evaluate(&game), [pillaged_farm_food, farm_food + 100]);

        game.districts
            .get_mut(district)
            .unwrap()
            .buildings
            .set_pillaged(BuildingKind::WaterMill, true);
        assert_eq!(evaluate(&game), [pillaged_farm_food, farm_food]);
    }

    #[test]
    fn worked_plot_feature_yields_follow_the_first_same_owner_claim() {
        use crate::ordinary_content::BuildingEffect;

        let mut rules = Ruleset::stock();
        rules
            .buildings
            .get_mut(BuildingKind::Marae)
            .unwrap()
            .effects
            .push(BuildingEffect::RainforestMarshScience(300));
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(4, 3, false, Plot::default());
        game.systems.geography.wonders.clear();
        game.systems.environment.hazards.clear();
        let owner = game.active_player;
        let rival = game.players.ids().find(|&id| id != owner).unwrap();
        let shared = PlotId(6);
        let exclusive = PlotId(7);
        let add_city = |game: &mut Game, city_owner, center, plots: &[PlotId], marae| {
            let city = game.cities.insert(City {
                owner: city_owner,
                plot: center,
                territory: plots.iter().copied().collect(),
                ..City::default()
            });
            let district = game.districts.insert(District {
                city,
                plot: center,
                kind: DistrictKind::TheaterSquare,
                buildings: if marae {
                    [BuildingKind::Marae].into()
                } else {
                    BuildingInventory::default()
                },
                ..District::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(district);
            (city, district)
        };
        add_city(&mut game, rival, PlotId(0), &[shared], true);
        let (first, first_district) = add_city(&mut game, owner, PlotId(4), &[shared], false);
        let (city, district) = add_city(&mut game, owner, PlotId(5), &[shared, exclusive], true);
        // The raw territory claims still apply if the first city is missing here.
        game.players.get_mut(owner).unwrap().cities = vec![city];
        for plot in [shared, exclusive] {
            let tile = game.board.get_mut(plot).unwrap();
            tile.owner = Some(owner);
            tile.feature = Some(Feature::Marsh);
        }

        let evaluate = |game: &Game| {
            let compose = worked_plot_yields_for_city(
                &rules,
                game,
                city,
                game.cities.get(city).unwrap(),
                Some(&rules.improvements),
            );
            [shared, exclusive].map(|plot| {
                let yields = compose(plot);
                assert_eq!(yields, worked_plot_yields(&rules, game, city, plot));
                yields
            })
        };
        let [blocked, granted] = evaluate(&game);
        assert_eq!(granted.faith, blocked.faith + 100);
        assert_eq!(granted.science, blocked.science);
        assert!(granted.science >= 300);

        game.districts
            .get_mut(first_district)
            .unwrap()
            .buildings
            .install(BuildingKind::Marae);
        assert_eq!(evaluate(&game), [granted, granted]);
        game.districts.get_mut(district).unwrap().pillaged = true;
        assert_eq!(evaluate(&game), [granted, blocked]);

        game.districts.get_mut(first_district).unwrap().pillaged = true;
        assert_eq!(evaluate(&game), [blocked, blocked]);
        game.districts.get_mut(district).unwrap().pillaged = false;
        game.cities
            .get_mut(first)
            .unwrap()
            .territory
            .remove(&shared);

        let restored = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        assert_eq!(evaluate(&restored), [granted, granted]);
    }

    #[test]
    fn food_only_query_keeps_production_adjacency_for_lijia_food() {
        use crate::production::ConstructionStatus;

        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(4, 3, false, Plot::default());
        let owner = game.active_player;
        let center = PlotId(4);
        let plot = PlotId(5);
        let kind = DistrictKind::IndustrialZone;
        let city = game.cities.insert(City {
            owner,
            plot: center,
            population: 3,
            loyalty: 100,
            ..City::default()
        });
        let district = game.districts.insert(District {
            city,
            plot,
            kind,
            construction: ConstructionStatus::Complete,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(owner);
        tile.district = Some(district);
        game.board.get_mut(PlotId(6)).unwrap().improvement = Some(Improvement {
            kind: ImprovementKind::Quarry,
            pillaged: false,
        });

        let tile = game.board.get_mut(center).unwrap();
        tile.owner = Some(owner);
        tile.city = Some(city);
        let player = game.players.get_mut(owner).unwrap();
        player.cities.push(city);
        player.civilization = Some(PlayerCivilization::Major(CivilizationKind::China));
        player.leader = Some(LeaderKind::Yongle);
        let food = |game: &Game| {
            let food = city_food(&rules, game, city);
            assert_eq!(food, city_yields(&rules, game, city).food);
            food
        };
        let ordinary_food = food(&game);
        game.cities.get_mut(city).unwrap().production =
            Some(Production::Project(ProjectKind::LijiaFood));
        let with_adjacency = food(&game);

        game.cities.get_mut(city).unwrap().amenities_bonus += 20;
        let ecstatic_food = food(&game);
        assert!(ecstatic_food > with_adjacency);
        game.players.get_mut(owner).unwrap().kind = PlayerKind::CityState;
        assert!(food(&game) < ecstatic_food);

        game.players.get_mut(owner).unwrap().kind = PlayerKind::Major;
        game.cities.get_mut(city).unwrap().amenities_bonus -= 20;
        game.board
            .get_mut(PlotId(6))
            .unwrap()
            .improvement
            .as_mut()
            .unwrap()
            .pillaged = true;
        assert!(with_adjacency > food(&game));
        game.cities.get_mut(city).unwrap().production = None;
        assert_eq!(ordinary_food, food(&game));
    }

    #[test]
    fn settlement_reads_local_modifiers_for_city_and_district_conditions() {
        use crate::modifier::Condition;
        use crate::production::ConstructionStatus;

        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(5, 3, false, Plot::default());
        game.systems.geography.wonders.clear();
        let owner = game.active_player;
        let center = PlotId(5);
        let campus = PlotId(6);
        let other_center = PlotId(9);
        let city = game.cities.insert(City {
            owner,
            plot: center,
            territory: [center, campus].into(),
            population: 1,
            loyalty: 100,
            amenities_bonus: 1,
            workforce: Some(crate::city_economy::Workforce::default()),
            ..City::default()
        });
        let other_city = game.cities.insert(City {
            owner,
            plot: other_center,
            territory: [other_center].into(),
            population: 1,
            loyalty: 100,
            amenities_bonus: 1,
            workforce: Some(crate::city_economy::Workforce::default()),
            ..City::default()
        });
        game.players.get_mut(owner).unwrap().cities = vec![city, other_city];
        for (plot, city) in [(center, city), (other_center, other_city)] {
            let tile = game.board.get_mut(plot).unwrap();
            tile.owner = Some(owner);
            tile.city = Some(city);
            tile.terrain = Terrain::Grassland;
        }
        let district = game.districts.insert(District {
            city,
            plot: campus,
            kind: DistrictKind::Campus,
            construction: ConstructionStatus::Complete,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        let tile = game.board.get_mut(campus).unwrap();
        tile.owner = Some(owner);
        tile.district = Some(district);
        tile.terrain = Terrain::Plains;
        game.board.get_mut(PlotId(7)).unwrap().feature = Some(Feature::Geothermal);

        let queries = CitySettlementQueries::new(owner, None);
        let opening = |game: &Game| {
            queries
                .opening_yields(
                    &rules,
                    game,
                    &[city, other_city],
                    &ActivePolicySources::new(&rules, game, owner),
                )
                .map(|(_, facts)| facts.yields)
                .collect::<Vec<_>>()
        };
        let before = opening(&game);
        let base = district_adjacency(&rules, &game, campus, DistrictKind::Campus);
        assert!(base.science > 0);

        let research = Modifier {
            target: Target::City,
            condition: Condition::Terrain(Terrain::Plains),
            effect: Effect::DistrictAdjacencyPercent {
                district: DistrictKind::Campus,
                percent: 100,
            },
        };
        let gold = Modifier {
            target: Target::City,
            condition: Condition::Terrain(Terrain::Grassland),
            effect: Effect::FlatYields(Yields {
                gold: 100,
                ..Yields::ZERO
            }),
        };
        game.players
            .get_mut(owner)
            .unwrap()
            .modifiers
            .push(gold.clone());
        game.cities
            .get_mut(city)
            .unwrap()
            .modifiers
            .extend([research, gold]);
        let local = game.cities.get(city).unwrap();
        let prepared = CityYieldModifiers::new(&rules, &game, city, local, None);
        assert_eq!(
            prepared.modifiers,
            modifiers(&rules, &game, owner, Some(local))
                .into_iter()
                .filter(|modifier| modifier.target == Target::City)
                .collect::<Vec<_>>(),
        );
        let after = opening(&game);
        assert_eq!(after[0].gold - before[0].gold, 200);
        assert_eq!(after[1].gold - before[1].gold, 100);
        assert_eq!(
            district_adjacency(&rules, &game, campus, DistrictKind::Campus).science,
            2 * base.science,
        );
        let other = game.cities.get(other_city).unwrap();
        let other_modifiers = CityYieldModifiers::new(&rules, &game, other_city, other, None);
        assert_eq!(
            district_adjacency_with_modifiers(
                &rules,
                &game,
                DistrictAdjacencySite::Plot(campus, DistrictKind::Campus),
                DistrictAdjacencyMode::Current,
                Some(&other_modifiers),
                None,
            )
            .science,
            2 * base.science,
        );
        assert_eq!(after[0].science - before[0].science, base.science);
        assert_eq!(after[1].science, before[1].science);
    }

    #[test]
    fn improvement_amenities_share_the_live_scan_and_use_live_special_sources_for_projections() {
        let mut rules = Ruleset::stock();
        rules
            .improvements
            .get_mut(ImprovementKind::Farm)
            .unwrap()
            .amenities = 4;
        rules
            .improvements
            .get_mut(ImprovementKind::CityPark)
            .unwrap()
            .amenities = 3;
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(15, 3, false, Plot::default());
        game.board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Coast;
        let owner = game.active_player;
        let city = game.cities.insert(City {
            owner,
            plot: PlotId(10),
            population: 1,
            territory: [1, 4, 5, 6, 8, 13, 14, 100].map(PlotId).into(),
            ..City::default()
        });
        for (plot, kind, pillaged) in [
            (1, ImprovementKind::CityPark, false),
            (4, ImprovementKind::CahokiaMounds, false),
            (5, ImprovementKind::CahokiaMounds, false),
            (6, ImprovementKind::CahokiaMounds, true),
            (8, ImprovementKind::Farm, false),
            (13, ImprovementKind::CityPark, false),
            (14, ImprovementKind::Farm, true),
        ] {
            game.board.get_mut(PlotId(plot)).unwrap().improvement =
                Some(crate::model::Improvement { kind, pillaged });
        }
        let live_balance = |game: &Game, recipient: &City| {
            let powered = PoweredBuildingAmenities::new(&rules, game, owner);
            non_luxury_amenities(
                &rules,
                game,
                city,
                recipient,
                &powered,
                CityAmenityInputs {
                    war_weariness: 0,
                    regional_buildings: Some(0),
                },
                None,
            )
            .base
        };
        let live = game.cities.get(city).unwrap();
        let before_civic = live_balance(&game, live);
        let mut projected = live.clone();
        assert_eq!(before_civic, live_balance(&game, &projected));
        projected.territory = [PlotId(8)].into();
        assert_eq!(before_civic - live_balance(&game, &projected), 6);
        assert_eq!(
            crate::diplomacy::special_improvement_amenities(&game, city),
            2
        );

        game.players
            .get_mut(owner)
            .unwrap()
            .civics
            .insert(CivicId::NaturalHistory);
        let live = game.cities.get(city).unwrap();
        assert_eq!(live_balance(&game, live), before_civic + 1);
        assert_eq!(live_balance(&game, &projected), before_civic - 5);
        assert_eq!(
            crate::diplomacy::special_improvement_amenities(&game, city),
            3
        );
    }

    #[test]
    fn local_amenity_modifiers_preserve_legacy_source_order_and_detached_recipients() {
        use crate::modifier::Condition;
        use crate::production::ConstructionStatus;

        let mut rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(5, 3, false, Plot::default());
        let owner = game.active_player;
        let other_owner = game.players.ids().find(|&id| id != owner).unwrap();
        let local_plot = PlotId(5);
        let make_modifier = |value| Modifier {
            target: Target::City,
            effect: Effect::Amenities(value),
            condition: Condition::Always,
        };
        let mut add_city = |owner, plot, amount| {
            game.cities.insert(City {
                owner,
                plot,
                population: 1,
                modifiers: vec![make_modifier(amount)],
                ..City::default()
            })
        };
        let local = add_city(owner, local_plot, 4);
        let remote = add_city(owner, PlotId(9), 7);
        let same_plot = add_city(other_owner, local_plot, 8);
        let plot = game.board.get_mut(local_plot).unwrap();
        plot.city = Some(local);
        plot.owner = Some(owner);

        let player = game.players.get_mut(owner).unwrap();
        player.government = Some(GovernmentKind::Chiefdom);
        player.policies.clear();
        player.policies.insert(PolicyKind::UrbanPlanning);
        player.modifiers.extend([
            make_modifier(1),
            Modifier {
                target: Target::Player,
                ..make_modifier(99)
            },
            Modifier {
                effect: Effect::Housing(99),
                ..make_modifier(99)
            },
        ]);
        rules
            .governments
            .get_mut(GovernmentKind::Chiefdom)
            .unwrap()
            .modifiers
            .push(make_modifier(2));
        rules.policies.insert(
            PolicyKind::UrbanPlanning,
            PolicyDef {
                slot: PolicySlot::Economic,
                requirements: Requirements {
                    resource: Some(ResourceKind::Iron),
                    ..Requirements::default()
                },
                modifiers: vec![make_modifier(3).into()],
                ..PolicyDef::default()
            },
        );
        let district = game.districts.insert(District {
            city: local,
            kind: DistrictKind::Campus,
            construction: ConstructionStatus::Complete,
            buildings: [BuildingKind::Library].into(),
            ..District::default()
        });
        game.cities.get_mut(local).unwrap().districts.push(district);
        rules
            .buildings
            .get_mut(BuildingKind::Library)
            .unwrap()
            .modifiers
            .push(make_modifier(5));
        for (wonder, city, amount) in [
            (WonderKind::Pyramids, local, 6),
            (WonderKind::Colosseum, remote, 9),
        ] {
            game.world.wonders.insert(wonder, city);
            rules
                .wonders
                .get_mut(wonder)
                .unwrap()
                .modifiers
                .push(make_modifier(amount));
        }

        let check = |game: &Game, id: CityId, city: &City, values: &[i32]| {
            let prepared = ActivePolicySources::new(&rules, game, owner);
            let expected: Vec<_> = modifiers(&rules, game, city.owner, Some(city))
                .into_iter()
                .filter(|m| m.target == Target::City && matches!(m.effect, Effect::Amenities(_)))
                .collect();
            let amounts: Vec<_> = expected
                .iter()
                .map(|m| match m.effect {
                    Effect::Amenities(amount) => amount,
                    _ => unreachable!(),
                })
                .collect();
            assert_eq!(amounts, values);
            for policies in [None, Some(&prepared)] {
                assert_eq!(
                    collect_local_amenity_modifiers(&rules, game, id, city, policies),
                    expected,
                );
                assert_eq!(
                    local_amenity_modifiers(&rules, game, id, city, policies),
                    values.iter().sum::<i32>(),
                );
            }
        };

        check(
            &game,
            local,
            game.cities.get(local).unwrap(),
            &[1, 2, 4, 5, 6],
        );
        let original = amenities(&rules, &game, local);
        game.players
            .get_mut(owner)
            .unwrap()
            .resources
            .insert(ResourceKind::Iron, 1);
        check(
            &game,
            local,
            game.cities.get(local).unwrap(),
            &[1, 2, 3, 4, 5, 6],
        );
        assert_eq!(amenities(&rules, &game, local), original + 3);
        let mut detached = game.cities.get(local).unwrap().clone();
        detached.modifiers = vec![make_modifier(99)];
        check(&game, local, &detached, &[1, 2, 3, 4, 5, 6]);

        game.world.pillaged_wonders.insert(WonderKind::Pyramids);
        detached.owner = other_owner;
        check(&game, local, &detached, &[2, 8]);
        game.board.get_mut(local_plot).unwrap().city = None;
        check(
            &game,
            local,
            game.cities.get(local).unwrap(),
            &[1, 2, 3, 4, 5],
        );
        check(
            &game,
            same_plot,
            game.cities.get(same_plot).unwrap(),
            &[2, 8],
        );
    }

    #[test]
    fn district_production_quantizes_selected_sources_before_the_government_factor() {
        use crate::modifier::Condition;
        use crate::production::{government_factor_q8, mul_q8, percent_q8};

        let mut rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(5, 3, false, Plot::default());
        game.systems.geography.wonders.clear();
        let owner = game.active_player;
        let other_owner = game.players.ids().find(|&id| id != owner).unwrap();
        let center = PlotId(5);
        let order = Production::District {
            kind: DistrictKind::Seowon,
            plot: PlotId(6),
            layout: Default::default(),
        };
        let city = game.cities.insert(City {
            owner,
            plot: center,
            production: Some(order),
            ..City::default()
        });
        let player = game.players.get_mut(owner).unwrap();
        player.government = Some(GovernmentKind::Chiefdom);
        player.policies.clear();
        let government = rules.governments.get_mut(GovernmentKind::Chiefdom).unwrap();
        government.abilities.district_production_percent = 13;
        let stage = government_factor_q8(13);
        assert_eq!(production_percent(&rules, &game, city), 13);
        assert_eq!(stock_production_work_rate(&rules, &game, city).0, stage);

        let modifier = |amount| Modifier {
            target: Target::City,
            condition: Condition::District(DistrictKind::Campus),
            effect: Effect::ProductionPercent(amount),
        };
        game.players.get_mut(owner).unwrap().modifiers.extend([
            modifier(1),
            Modifier {
                target: Target::Player,
                ..modifier(50)
            },
            Modifier {
                condition: Condition::District(DistrictKind::Seowon),
                ..modifier(50)
            },
            Modifier {
                condition: Condition::Always,
                ..modifier(50)
            },
        ]);
        game.cities
            .get_mut(city)
            .unwrap()
            .modifiers
            .push(modifier(1));
        for (source_owner, plot, amount) in [
            (owner, center, -2),
            (owner, PlotId(9), 50),
            (other_owner, center, 50),
        ] {
            game.cities.insert(City {
                owner: source_owner,
                plot,
                modifiers: vec![modifier(amount)],
                ..City::default()
            });
        }
        rules
            .governments
            .get_mut(GovernmentKind::Chiefdom)
            .unwrap()
            .modifiers
            .push(modifier(1));
        let check = |game: &Game| {
            assert_eq!(production_percent(&rules, game, city), 14);
            let sources = 3 * percent_q8(1) + percent_q8(-2);
            assert_eq!(
                stock_production_work_rate(&rules, game, city).0,
                mul_q8(256 + sources, stage)
            );
        };
        check(&game);
        game.board.get_mut(center).unwrap().city = Some(city);
        game.board.get_mut(center).unwrap().owner = Some(owner);
        check(&game);

        game.cities.get_mut(city).unwrap().production =
            Some(Production::Building(BuildingKind::Monument));
        assert_eq!(production_percent(&rules, &game, city), 0);
        assert_eq!(stock_production_work_rate(&rules, &game, city).0, 256);
    }

    #[test]
    fn opening_income_shares_eligible_policy_sources_across_recipients() {
        use crate::modifier::{
            BuildingYieldCondition, BuildingYieldModifier, Condition, Operation, Value,
            recipient::{self, Adjustment, DistrictCondition, DistrictModifier},
        };
        use crate::ordinary_content::{CityCondition, PolicyEffect};
        use crate::production::ConstructionStatus;
        use crate::rules::DistrictFamily;

        let food = |food| Yields {
            food,
            ..Yields::ZERO
        };
        let large_city = CityCondition::PopulationAtLeast(2);
        let mut rules = Ruleset::stock();
        rules
            .buildings
            .get_mut(BuildingKind::Library)
            .unwrap()
            .yields
            .food = 100;
        rules.policies.insert(
            PolicyKind::UrbanPlanning,
            PolicyDef {
                slot: PolicySlot::Economic,
                requirements: Requirements {
                    technology: Some(TechnologyId::Pottery),
                    ..Requirements::default()
                },
                effects: vec![
                    PolicyEffect::CityYields(large_city, food(300)),
                    PolicyEffect::CityYieldPercent(large_city, food(100)),
                    PolicyEffect::ImprovementYields(ImprovementKind::Farm, food(700)),
                    PolicyEffect::BuildingYieldModifier(BuildingYieldModifier {
                        district: DistrictKind::Campus,
                        condition: BuildingYieldCondition::City(large_city),
                        operation: Operation::AddPercent(Value::Food(100)),
                    }),
                ],
                modifiers: vec![
                    recipient::Modifier::District(DistrictModifier::AdjacencyPercent(Adjustment {
                        conditions: vec![DistrictCondition::Family(DistrictFamily::Campus)],
                        value: 100,
                    }))
                    .into(),
                    Modifier {
                        target: Target::City,
                        condition: Condition::Always,
                        effect: Effect::FlatYields(food(100)),
                    }
                    .into(),
                ],
                ..PolicyDef::default()
            },
        );
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(5, 3, false, Plot::default());
        game.systems.geography.wonders.clear();
        game.systems.environment.hazards.clear();
        let owner = game.active_player;
        let [center, campus, farm, other_center] = [5, 6, 10, 9].map(PlotId);
        let mut add_city = |plot, population, territory| {
            let id = game.cities.insert(City {
                owner,
                plot,
                population,
                territory,
                loyalty: 100,
                amenities_bonus: 1,
                workforce: Some(crate::city_economy::Workforce::default()),
                ..City::default()
            });
            let tile = game.board.get_mut(plot).unwrap();
            tile.city = Some(id);
            tile.owner = Some(owner);
            id
        };
        let city = add_city(center, 2, [center, campus, farm].into());
        let other = add_city(other_center, 1, [other_center].into());
        let district = game.districts.insert(District {
            city,
            plot: campus,
            kind: DistrictKind::Campus,
            construction: ConstructionStatus::Complete,
            buildings: [BuildingKind::Library].into(),
            ..District::default()
        });
        let local = game.cities.get_mut(city).unwrap();
        local.districts.push(district);
        local.worked_plots.insert(farm);
        let tile = game.board.get_mut(campus).unwrap();
        tile.owner = Some(owner);
        tile.district = Some(district);
        game.board.get_mut(PlotId(7)).unwrap().feature = Some(Feature::Geothermal);
        let tile = game.board.get_mut(farm).unwrap();
        tile.owner = Some(owner);
        tile.improvement = Some(Improvement {
            kind: ImprovementKind::Farm,
            pillaged: false,
        });
        let player = game.players.get_mut(owner).unwrap();
        player.cities = vec![city, other];
        player.civilization = None;
        player.leader = None;
        player.policies.clear();

        let yields = |game: &Game| {
            let policies = ActivePolicySources::new(&rules, game, owner);
            CitySettlementQueries::new(owner, None)
                .opening_yields(&rules, game, &[city, other], &policies)
                .map(|(id, facts)| {
                    assert_eq!(facts.yields, city_yields(&rules, game, id));
                    assert_eq!(facts.yields.food, city_food(&rules, game, id));
                    facts.yields
                })
                .collect::<Vec<_>>()
        };
        let baseline = yields(&game);
        let adjacent_science =
            district_adjacency(&rules, &game, campus, DistrictKind::Campus).science;
        let player = game.players.get_mut(owner).unwrap();
        player.policies.insert(PolicyKind::UrbanPlanning);
        assert_eq!(yields(&game), baseline);

        game.players
            .get_mut(owner)
            .unwrap()
            .technologies
            .insert(TechnologyId::Pottery);
        let active = yields(&game);
        assert_eq!(active[0].food, 2 * (baseline[0].food + 1200));
        assert_eq!(active[0].science, baseline[0].science + adjacent_science);
        assert_eq!(active[1], baseline[1] + food(100));
    }

    #[test]
    fn city_settlement_shares_plot_yields_with_food_culture_and_ranking() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(4, 3, false, Plot::default());
        let owner = game.active_player;
        let center = PlotId(5);
        let worked = PlotId(6);
        let candidate = PlotId(9);
        let city = game.cities.insert(City {
            owner,
            plot: center,
            population: 1,
            territory: [center, worked, candidate].into(),
            worked_plots: [worked].into(),
            workforce: Some(crate::city_economy::Workforce::default()),
            ..City::default()
        });
        for plot in [center, worked, candidate] {
            let tile = game.board.get_mut(plot).unwrap();
            tile.owner = Some(owner);
            tile.terrain = Terrain::Grassland;
        }
        game.board.get_mut(worked).unwrap().improvement = Some(Improvement {
            kind: ImprovementKind::Farm,
            pillaged: false,
        });
        game.board.get_mut(center).unwrap().city = Some(city);
        game.players.get_mut(owner).unwrap().cities.push(city);

        let queries = CitySettlementQueries::new(owner, None);
        let mut snapshot = WorkedPlotYieldSnapshot::default();
        let (yields, _, culture) =
            queries.city_yields_before_production(&rules, &game, &[city], city, &snapshot);
        assert_eq!(snapshot.plots.borrow().len(), 2);
        assert_eq!(
            queries.city_food(&rules, &game, &[city], city, &snapshot),
            yields.food
        );
        assert_eq!(city_food(&rules, &game, city), yields.food);
        assert_eq!(
            queries.city_border_culture(&rules, &game, &[city], city, &snapshot),
            culture
        );
        assert_eq!(snapshot.plots.borrow().len(), 2);
        // Three reads share one composition of the center and worked plot.
        let mut uncached = game.clone();
        crate::city_economy::assign_citizens(&rules, &mut uncached, city);
        crate::city_economy::assign_citizens_with_snapshot(
            &rules,
            &mut game,
            city,
            Some(&snapshot),
        );
        assert_eq!(snapshot.plots.borrow().len(), 2);
        assert_eq!(
            crate::city_economy::citizen_tiles(&rules, &game, city),
            crate::city_economy::citizen_tiles(&rules, &uncached, city)
        );

        // A newly pillaged improvement must be read from the new state.
        let before_pillage = worked_plot_yields(&rules, &game, city, worked);
        snapshot.clear();
        game.board.get_mut(worked).unwrap().improvement = Some(Improvement {
            kind: ImprovementKind::Farm,
            pillaged: true,
        });
        let compose =
            worked_plot_yields_for_city(&rules, &game, city, game.cities.get(city).unwrap(), None);
        let after_pillage = worked_plot_yields(&rules, &game, city, worked);
        assert_ne!(before_pillage, after_pillage);
        assert_eq!(snapshot.read_or_compose(worked, &compose), after_pillage);
        assert_eq!(snapshot.plots.borrow().len(), 1);
    }

    #[test]
    fn owner_yield_facts_share_factory_power_and_amenities_for_live_city_owners() {
        let mut rules = Ruleset::stock();
        rules
            .resources
            .get_mut(ResourceKind::Diamonds)
            .unwrap()
            .amenity_cities = 1;
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.systems.luxury_amenities = None;
        game.board = Board::new(16, 8, false, Plot::default());
        let owner = game.active_player;
        let rival = game.players.ids().find(|&id| id != owner).unwrap();
        game.players.get_mut(owner).unwrap().civilization =
            Some(PlayerCivilization::Major(CivilizationKind::Rome));
        let add_city = |game: &mut Game, owner, plot| {
            let city = game.cities.insert(City {
                owner,
                plot,
                population: 6,
                territory: [plot].into(),
                ..City::default()
            });
            *game.board.get_mut(plot).unwrap() = Plot {
                city: Some(city),
                owner: Some(owner),
                ..Plot::default()
            };
            city
        };
        let add_building =
            |game: &mut Game, city, plot, kind: DistrictKind, building: BuildingKind| {
                let district = game.districts.insert(District {
                    city,
                    plot: PlotId(plot),
                    kind,
                    buildings: [building.into()].into(),
                    ..District::default()
                });
                game.cities.get_mut(city).unwrap().districts.push(district);
                district
            };
        let first = add_city(&mut game, owner, PlotId(0));
        let second = add_city(&mut game, owner, PlotId(6));
        let shared_source = add_city(&mut game, owner, PlotId(3));
        let foreign = add_city(&mut game, rival, PlotId(10));
        // Captured and omitted cities are evaluated by live ownership.
        game.players.get_mut(owner).unwrap().cities = vec![first, second, foreign];
        game.players.get_mut(rival).unwrap().cities = vec![shared_source];
        for (city, site) in [(shared_source, 19), (foreign, 26)] {
            add_building(
                &mut game,
                city,
                site,
                DistrictKind::IndustrialZone,
                BuildingKind::Factory,
            );
            game.cities.get_mut(city).unwrap().production =
                Some(Production::Project(ProjectKind::IndustrialZoneLogistics));
        }
        let stadium = add_building(
            &mut game,
            shared_source,
            4,
            DistrictKind::EntertainmentComplex,
            BuildingKind::Stadium,
        );
        add_building(
            &mut game,
            foreign,
            11,
            DistrictKind::Neighborhood,
            BuildingKind::ShoppingMall,
        );
        for recipient in [first, second] {
            assert_eq!(
                environment::regional_yields(&rules, &game, recipient).production,
                600
            );
        }
        assert_eq!(
            environment::regional_yields(&rules, &game, foreign).production,
            0
        );

        let input = [foreign, CityId(u32::MAX), second, first, second];
        for competing_luxuries in [false, true] {
            if competing_luxuries {
                game.players
                    .get_mut(owner)
                    .unwrap()
                    .resources
                    .insert(ResourceKind::Diamonds, 1);
            }
            assert_eq!(environment::city_amenities(&rules, &game, first), 2);
            assert_eq!(environment::city_amenities(&rules, &game, second), 2);
            assert_eq!(environment::city_amenities(&rules, &game, foreign), 1);
            let quote = |id, facts: CityYieldFacts| (id, facts.yields, facts.happiness);
            let expected: Vec<_> = input
                .into_iter()
                .filter_map(|id| city_yield_facts(&rules, &game, id).map(|facts| quote(id, facts)))
                .collect();
            let actual: Vec<_> = owner_city_yield_facts(&rules, &game, owner, &input)
                .map(|(id, facts)| quote(id, facts))
                .collect();
            assert_eq!(actual, expected);
        }
        game.districts.get_mut(stadium).unwrap().pillaged = true;
        assert_eq!(environment::city_amenities(&rules, &game, second), 2);
        environment::refresh_city_power(&rules, &mut game, shared_source);
        game.cities.get_mut(shared_source).unwrap().production = None;
        assert_eq!(environment::city_amenities(&rules, &game, second), 0);
        game.districts
            .get_mut(stadium)
            .unwrap()
            .buildings
            .set_pillaged(BuildingKind::Stadium, true);
        game.cities.get_mut(shared_source).unwrap().production =
            Some(Production::Project(ProjectKind::IndustrialZoneLogistics));
        assert_eq!(environment::city_amenities(&rules, &game, second), 0);
    }
}
