//! Derived gameplay values. All queries are pure and consume no RNG.
pub mod construction;
pub mod housing;
pub mod improvement_adjacency;
pub mod movement;
use crate::city_economy::{HappinessLevel, amenity_demand};
use crate::civilization::{self, ContentKind};
use crate::modifier::{Adjustments, Context, Effect, Modifier, Target, city_modifiers};
use crate::{ids::*, model::*, rules::*, yields::Yields};

pub fn is_water(plot: &Plot) -> bool {
    matches!(plot.terrain, Terrain::Coast | Terrain::Ocean)
}
pub fn is_passable_land(plot: &Plot) -> bool {
    !is_water(plot) && plot.terrain != Terrain::Mountain
}

pub fn workable_plots(game: &Game, city: CityId) -> Vec<PlotId> {
    workable_plots_inner(None, game, city, false)
}
pub fn workable_plots_with_rules(rules: &Ruleset, game: &Game, city: CityId) -> Vec<PlotId> {
    let mountains = game
        .cities
        .get(city)
        .and_then(|c| game.players.get(c.owner))
        .is_some_and(|p| crate::civilization::traits::can_work_mountains(rules, p));
    workable_plots_inner(Some(rules), game, city, mountains)
}
fn workable_plots_inner(
    rules: Option<&Ruleset>,
    game: &Game,
    city: CityId,
    mountains: bool,
) -> Vec<PlotId> {
    let Some(city) = game.cities.get(city) else {
        return Vec::new();
    };
    city.territory
        .iter()
        .copied()
        .filter(|p| {
            !crate::production::wonder_site_reserved(game, *p)
                && game.board.distance(city.plot, *p).is_some_and(|d| d <= 3)
                && game.board.get(*p).is_some_and(|p| match rules {
                    Some(rules) => {
                        workable_plot_from_facts_with_rules(rules, city.owner, p, mountains)
                    }
                    None => workable_plot_from_facts(city.owner, p, mountains),
                })
        })
        .collect()
}
pub fn workable_plot_from_facts(owner: PlayerId, plot: &Plot, can_work_mountains: bool) -> bool {
    plot.owner == Some(owner)
        && (can_work_mountains || plot.terrain != Terrain::Mountain)
        && plot.district.is_none()
        && plot.wonder.is_none()
        && !plot
            .improvement
            .as_ref()
            .is_some_and(|i| matches!(i.kind.as_str(), "nazca_line" | "ski_resort"))
}

/// Rules-aware tile workability, including custom improvement permissions.
pub fn workable_plot_from_facts_with_rules(
    rules: &Ruleset,
    owner: PlayerId,
    plot: &Plot,
    can_work_mountains: bool,
) -> bool {
    plot.owner == Some(owner)
        && (can_work_mountains || plot.terrain != Terrain::Mountain)
        && plot.district.is_none()
        && plot.wonder.is_none()
        && !plot.improvement.as_ref().is_some_and(|i| {
            i.kind == "nazca_line" || rules.improvements.get(&i.kind).is_some_and(|d| !d.workable)
        })
}

pub fn housing(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    housing::whole(rules, game, city)
}
/// Net Amenities after population demand.
pub fn amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let balance = non_luxury_amenities(rules, game, city, c);
    balance.with_luxuries(luxury_amenities_for_city(
        rules,
        game,
        c.owner,
        city,
        Some(balance),
    ))
}

pub fn happiness(rules: &Ruleset, game: &Game, city: CityId) -> HappinessLevel {
    HappinessLevel::from_amenities(amenities(rules, game, city))
}

#[derive(Clone, Copy)]
struct AmenityBalance {
    base: i32,
    add: i32,
    percent: i32,
}

impl AmenityBalance {
    fn with_luxuries(self, luxuries: i32) -> i32 {
        apply_percent(
            self.base.saturating_add(luxuries).saturating_add(self.add),
            self.percent,
        )
    }
}

fn non_luxury_amenities(
    rules: &Ruleset,
    game: &Game,
    city_id: CityId,
    city: &City,
) -> AmenityBalance {
    let context = city_context(game, city);
    let modifier_amenities = modifiers(rules, game, city.owner, Some(city))
        .into_iter()
        .filter_map(|m| match m.effect {
            Effect::Amenities(v) if m.target == Target::City && m.condition.matches(&context) => {
                Some(v)
            }
            _ => None,
        })
        .sum();
    non_luxury_amenities_with_modifiers(
        rules,
        game,
        city_id,
        city,
        city_modifiers(rules, game, city_id),
        modifier_amenities,
    )
}

fn non_luxury_amenities_with_modifiers(
    rules: &Ruleset,
    game: &Game,
    city_id: CityId,
    city: &City,
    wonder_modifiers: Adjustments,
    modifier_amenities: i32,
) -> AmenityBalance {
    let mut total = city.amenities_bonus + 2 * i32::from(crate::capital::has_palace(game, city_id));
    for id in &city.districts {
        if let Some(d) = game.districts.get(*id)
            && crate::production::district_operational(d)
        {
            total += rules.districts.get(&d.kind).map_or(0, |d| d.amenities);
            for b in d.operating_buildings() {
                total += rules.buildings.get(b).map_or(0, |b| b.amenities);
            }
        }
    }
    for p in &city.territory {
        if let Some(i) = game.board.get(*p).and_then(|p| p.improvement.as_ref())
            && !i.pillaged
        {
            total += rules.improvements.get(&i.kind).map_or(0, |d| d.amenities);
        }
    }
    for (kind, id) in &game.world.wonders {
        if game.cities.get(*id).is_some_and(|c| c.plot == city.plot) {
            total += rules.wonders.get(kind).map_or(0, |d| d.amenities);
        }
    }
    total += modifier_amenities
        + crate::geography::city_amenities(game, city_id)
        + crate::diplomacy::city_amenities(rules, game, city_id)
        + crate::diplomacy::war_weariness_city_amenities(game, city_id)
        + crate::civilization::traits::amenities(rules, game, city_id)
        + crate::religion::amenities(rules, game, city_id)
        + crate::environment::city_amenities(rules, game, city_id)
        + crate::ordinary_content::amenities_without_modifiers(rules, game, city_id)
        + crate::diplomacy::citystate_amenities(game, city_id)
        + crate::diplomacy::special_improvement_amenities(game, city_id)
        + crate::culture::regional_bonuses(game, city_id).1
        - crate::bankruptcy::amenity_penalty(game, city.owner)
        - amenity_demand(city.population);
    AmenityBalance {
        base: total,
        add: wonder_modifiers.add.amenities,
        percent: wonder_modifiers.percent.amenities,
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
    game.units.iter().any(|(id, u)| {
        at_war(game, owner, u.owner)
            && game.board.distance(u.plot, plot) == Some(1)
            && (domain == Domain::Sea || !game.board.is_river_crossing(u.plot, plot))
            && (domain != Domain::Sea || crate::canals::naval_edge(rules, game, u.plot, plot))
            && (domain != Domain::Land
                || !(crate::bridges::deck(rules, game, u.plot)
                    || crate::bridges::deck(rules, game, plot))
                || crate::bridges::land_edge(rules, game, u.plot, plot))
            && rules
                .units
                .get(&u.kind)
                .is_some_and(|def| movement::projects_zone_of_control(def, domain == Domain::Sea))
            && include(id)
    })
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

pub fn tile_yields(rules: &Ruleset, game: &Game, plot: PlotId) -> Yields {
    tile_yields_inner(rules, game, plot, false)
}

// Flight uses the same conditional bonuses, excluding intrinsic map yields.
fn tile_yields_inner(rules: &Ruleset, game: &Game, plot: PlotId, flight: bool) -> Yields {
    let Some(p) = game.board.get(plot) else {
        return Yields::ZERO;
    };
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
    if crate::air::fallout_at(game, plot) || crate::environment::flood_at(game, plot) {
        return Yields::ZERO;
    }
    if crate::geography::natural_wonder_at(game, plot).is_some() {
        if flight {
            return Yields::ZERO;
        }
        return crate::geography::tile_yields(rules, game, plot)
            + crate::civilization::traits::contextual_plot_yields(rules, game, plot);
    }
    if p.terrain == Terrain::Mountain {
        return crate::civilization::traits::contextual_plot_yields(rules, game, plot);
    }
    if p.hills {
        y.production += 100;
    }
    match p.feature {
        Some(Feature::Woods) => y.production += 100,
        Some(Feature::Rainforest | Feature::Marsh | Feature::Floodplains | Feature::Oasis) => {
            y.food += 100
        }
        Some(Feature::Reef) => {
            y.food += 100;
            y.science += 100;
        }
        Some(Feature::Geothermal) => y.science += 100,
        _ => {}
    }
    if flight {
        y = Yields::ZERO;
    } else if let Some(r) = p.resource.as_ref().and_then(|k| rules.resources.get(k)) {
        y += r.yields;
    }
    if let Some(i) = &p.improvement
        && !i.pillaged
        && let Some(def) = rules.improvements.get(&i.kind)
    {
        y += def.yields;
        y += improvement_adjacency::effects(rules, game, plot).0;
        y += improvement_adjacency::context_yields(rules, game, plot);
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
    if let Some(player) = p.owner.and_then(|id| game.players.get(id)) {
        y += civilization::plot_yields(rules, player, p);
        y += crate::standard_rules::improvement_yield_bonus(player, p);
        y += crate::religion::plot_yields(rules, game, p.owner.unwrap(), plot);
    }
    y += crate::culture::corporation_tile_yields(game, plot);
    if !flight {
        y += crate::geography::tile_yields(rules, game, plot);
        y += crate::environment::plot_yield_adjustment(game, plot);
    }
    y += crate::civilization::traits::contextual_plot_yields(rules, game, plot);
    y
}
pub fn city_yields(rules: &Ruleset, game: &Game, id: CityId) -> Yields {
    let Some(c) = game.cities.get(id) else {
        return Yields::ZERO;
    };
    let mut y = worked_plot_yields(rules, game, id, c.plot);
    if crate::capital::has_palace(game, id) {
        y += Yields {
            production: 200,
            gold: 500,
            science: 200,
            culture: 100,
            ..Yields::ZERO
        };
    }
    for p in crate::city_economy::citizen_tiles(rules, game, id) {
        y += worked_plot_yields(rules, game, id, p);
    }
    y += crate::city_economy::specialist_yields(rules, game, id);
    y.science += (c.population as i32) * 50;
    y.culture += (c.population as i32) * 30;
    for id in &c.districts {
        if let Some(d) = game.districts.get(*id)
            && crate::production::district_operational(d)
        {
            if let Some(def) = rules.districts.get(&d.kind) {
                y += def.base_yields;
            }
            y += district_adjacency(rules, game, d.plot, &d.kind);
            for b in d.operating_buildings() {
                if let Some(def) = rules.buildings.get(b) {
                    let family = rules
                        .unique_content
                        .get(&d.kind)
                        .and_then(|u| u.replaces.as_deref())
                        .unwrap_or(&d.kind);
                    if let Some(district) = rules.districts.get(&d.kind) {
                        y += district.building_bonus_yields;
                    }
                    y += apply_yield_percent(
                        def.yields,
                        crate::ordinary_content::building_yield_percent(
                            rules, game, d.city, family,
                        ),
                    );
                }
            }
        }
    }
    let wonder_modifiers = city_modifiers(rules, game, id);
    y += wonder_modifiers.add.yields;
    for (_, route) in game.trade_routes.iter() {
        if route.origin == id {
            y += trade_route_yields(rules, game, route);
        }
    }
    y += crate::trade::incoming_yields(rules, game, id);
    y += crate::diplomacy::citystate_extra_city_yields(rules, game, id);
    y += crate::religion::city_yields(rules, game, id);
    y += crate::ordinary_content::city_yields_without_modifiers(rules, game, id);
    y.culture += crate::government::city_culture(rules, game, id);
    y += crate::government::city_yields(rules, game, id);
    y += crate::civilization::traits::city_yields(rules, game, id);
    y += crate::culture::city_yields(rules, game, id);
    y += crate::environment::city_yield_adjustment(rules, game, id);
    let context = city_context(game, c);
    let mut percent = crate::civilization::traits::city_yield_percent_by_type(rules, game, id)
        + crate::ordinary_content::city_yield_percent_without_wonder_modifiers(rules, game, id)
        + wonder_modifiers.percent.yields;
    percent.production += crate::government::city_production_percent(rules, game, id);
    percent.gold += crate::government::abilities(rules, game, c.owner).map_or(0, |a| {
        if a.established_governor_gold_percent != 0
            && crate::diplomacy::established_governor(game, id).is_some()
        {
            a.established_governor_gold_percent
        } else {
            0
        }
    });
    percent.science +=
        crate::culture::corporation_city_bonus(game, id, crate::culture::IndustryBonus::Science);
    percent.culture +=
        crate::culture::corporation_city_bonus(game, id, crate::culture::IndustryBonus::Culture);
    percent.gold +=
        crate::culture::corporation_city_bonus(game, id, crate::culture::IndustryBonus::Gold);
    percent.faith +=
        crate::culture::corporation_city_bonus(game, id, crate::culture::IndustryBonus::Faith);
    percent.science += crate::diplomacy::citystate_science_percent(rules, game, id);
    let mut modifier_amenities = 0;
    for m in modifiers(rules, game, c.owner, Some(c)) {
        if m.target == Target::City && m.condition.matches(&context) {
            match m.effect {
                Effect::FlatYields(v) => y += v,
                Effect::YieldPercent(v) => percent += v,
                Effect::Amenities(v) => modifier_amenities += v,
                Effect::ProductionPercent(v)
                    if !matches!(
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
    y = apply_yield_percent(y, percent);
    let y = crate::diplomacy::modify_city_yields(rules, game, id, y)
        .scale_percent(100 + crate::civilization::traits::city_yield_percent(rules, game, id));
    let balance = non_luxury_amenities_with_modifiers(
        rules,
        game,
        id,
        c,
        wonder_modifiers,
        modifier_amenities,
    );
    let luxuries = luxury_amenities_for_city(rules, game, c.owner, id, Some(balance));
    let happiness =
        HappinessLevel::from_amenities(balance.with_luxuries(luxuries)).non_food_yield_percent();
    let happiness = if happiness > 0 {
        apply_percent(
            happiness,
            crate::culture::empire_bonus(
                game,
                c.owner,
                crate::culture::EmpireBonusKind::HappinessYields,
            ),
        )
    } else {
        happiness
    };
    let mut y = y;
    y.production = apply_percent(y.production, happiness);
    y.gold = apply_percent(y.gold, happiness);
    y.science = apply_percent(y.science, happiness);
    y.culture = apply_percent(y.culture, happiness);
    y.faith = apply_percent(y.faith, happiness);
    let mut y = y.scale_percent(100 + crate::diplomacy::loyalty_yield_percent(game, id));
    y.production = apply_percent(
        y.production,
        crate::setup::game_difficulty::modifiers(game, c.owner).production_gold,
    );
    if let Some(Production::Project(key)) = &c.production
        && let Some(project) = rules.projects.get(key)
    {
        if let Some(process) = project.process {
            let production = production_yield(rules, game, id, y.production);
            match process {
                ProjectProcess::Food => y.food += production / 2,
                ProjectProcess::Faith => y.faith += production / 2,
                ProjectProcess::Gold => y.gold += production,
            }
            y.production = 0;
        } else {
            y += crate::production::district_projects::recurring_yield(
                rules,
                game,
                id,
                project,
                y.production,
            );
        }
    }
    let y = crate::civilization::complete::final_city_yields(rules, game, id, y);
    game.players
        .get(c.owner)
        .map_or(y, |p| p.generated_yields(y))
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
    if let Some(peer) = crate::tactics::reciprocal_escort(rules, game, id)
        && let Some(other) = unescorted_unit_stats(rules, game, peer)
    {
        let mobility = |id| {
            crate::tactics::has(game, id, "escort_mobility")
                || game
                    .units
                    .get(id)
                    .and_then(|u| rules.units.get(&u.kind))
                    .is_some_and(|d| d.escort_mobility)
        };
        own.movement = match (mobility(id), mobility(peer)) {
            (true, true) => own.movement.max(other.movement),
            (true, false) => own.movement,
            (false, true) => other.movement,
            (false, false) => own.movement.min(other.movement),
        };
    }
    Some(own)
}

/// Effective sight without computing movement, combat strength, or escort effects.
pub(crate) fn unit_sight_range(rules: &Ruleset, game: &Game, id: UnitId) -> Option<u32> {
    let unit = game.units.get(id)?;
    let definition = rules.units.get(&unit.kind)?;
    game.players.get(unit.owner)?;
    Some(effective_sight(rules, game, id, unit.owner, definition))
}

fn effective_sight(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    owner: PlayerId,
    definition: &UnitDef,
) -> u32 {
    definition.sight
        + crate::civilization::complete::sight_bonus(rules, game, id)
        + crate::tactics::sight_bonus(game, id)
        + if definition.domain == Domain::Sea {
            crate::culture::empire_bonus(game, owner, crate::culture::EmpireBonusKind::NavalSight)
                .max(0) as u32
        } else {
            0
        }
}

/// Capture only the participants affected by a formation-changing operation.
pub(crate) fn escort_allowances(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
) -> Vec<(UnitId, crate::MovementPoints)> {
    std::iter::once(id)
        .chain(crate::tactics::escort(game, id))
        .filter_map(|member| unit_stats(rules, game, member).map(|s| (member, s.movement)))
        .collect()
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
    let unit = game.units.get(id)?;
    let d = rules.units.get(&unit.kind)?;
    let melee =
        crate::diplomacy::unit_melee_override(game, &unit.kind, unit.owner).unwrap_or(d.melee);
    let wound_reduction: i32 =
        crate::ordinary_content::active_policy_effects(rules, game, unit.owner)
            .filter_map(|effect| {
                if let crate::ordinary_content::PolicyEffect::InjuryPenaltyReduction(percent) =
                    effect
                {
                    Some(percent)
                } else {
                    None
                }
            })
            .sum();
    let wounded = if crate::tactics::ignores_wounded_penalty(game, id) {
        0
    } else {
        apply_percent((100 - unit.hp).max(0) / 10, -wound_reduction.clamp(0, 100))
    };
    let (aura_strength, aura_movement) = crate::culture::military_aura(rules, game, id);
    let (retired_strength, retired_movement, _) =
        crate::culture::unit_retirement_bonuses(rules, game, id);
    let player = game.players.get(unit.owner)?;
    let class = class_key(d.class);
    let context = Context {
        terrain: game.board.get(unit.plot).map(|p| p.terrain),
        technologies: Some(&player.technologies),
        civics: Some(&player.civics),
        at_war: game.players.ids().any(|id| at_war(game, unit.owner, id)),
        unit_class: Some(class),
        ..Context::default()
    };
    let mut strength = crate::government::unit_combat_strength(rules, game, id)
        + aura_strength
        + crate::unit_economy::shortage_strength(rules, game, id)
        + retired_strength
        + crate::tactics::formation_strength(rules, game, id)
        + crate::diplomacy::levied_strength_bonus(game, id)
        + crate::congress::combat_modifier(game, class)
        + if d.class == UnitClass::Siege {
            crate::tactics::siege_strength_bonus(game, id)
        } else {
            0
        };
    let mut movement = d.movement;
    for m in modifiers(rules, game, unit.owner, None) {
        if m.target == Target::Unit && m.condition.matches(&context) {
            match m.effect {
                Effect::CombatStrength(v) => strength += v,
                Effect::Movement(v) => movement += v,
                _ => {}
            }
        }
    }
    movement += unit.training_movement_bonus
        + aura_movement
        + crate::diplomacy::levied_movement_bonus(game, id)
        + retired_movement
        + crate::civilization::complete::movement_bonus(rules, game, id)
        + crate::geography::movement_bonus(game, id)
        + crate::environment::naval_movement_bonus(rules, game, id)
        + crate::tactics::movement_bonus(rules, game, id)
        + crate::environment::unit_movement_bonus(game, unit.owner, &unit.kind)
        + crate::rock_bands::movement_bonus(game, id)
        + crate::religion::movement_bonus(rules, game, unit)
        + crate::ordinary_content::unit_movement_bonus(rules, game, id)
        + crate::congress::emergency_movement_bonus(game, unit.owner, unit.plot);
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
    Some(UnitStats {
        melee: if melee > 0 {
            (melee - wounded + strength).max(0)
        } else {
            0
        },
        ranged: if d.ranged > 0 {
            (d.ranged - wounded + strength).max(0)
        } else {
            0
        },
        bombard: if d.bombard > 0 {
            (d.bombard - wounded + strength).max(0)
        } else {
            0
        },
        movement: crate::MovementPoints::from_whole(movement.max(1)),
        range: d.range
            + policy_range
            + crate::tactics::range_bonus(rules, game, id)
            + if d.class == UnitClass::Siege {
                crate::tactics::siege_range_bonus(game, id)
            } else {
                0
            },
        sight: effective_sight(rules, game, id, unit.owner, d),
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

/// Reads only the unit's definition and its owner's technology and earned abilities.
pub fn movement_capabilities(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
) -> Option<MovementCapabilities> {
    let unit = game.units.get(id)?;
    let access = unit.kind == "archaeologist"
        && crate::ordinary_content::archaeologist_open_borders(rules, game, unit.owner);
    movement_capabilities_with_archaeology_access(rules, game, id, access)
}

pub(crate) fn movement_capabilities_with_archaeology_access(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    access: bool,
) -> Option<MovementCapabilities> {
    let unit = game.units.get(id)?;
    let definition = rules.units.get(&unit.kind)?;
    let player = game.players.get(unit.owner)?;
    let robot = definition.class == UnitClass::GiantDeathRobot;
    Some(MovementCapabilities {
        domain: definition.domain,
        archaeologist_borders: unit.kind == "archaeologist" && access,
        can_embark: definition.domain == Domain::Land
            && (robot
                || player.technologies.contains("shipbuilding")
                || crate::civilization::complete::can_embark(rules, game, id)),
        can_enter_ocean: player.technologies.contains("cartography")
            || crate::civilization::complete::can_enter_ocean(rules, game, id)
            || definition.domain == Domain::Land && robot
            || definition.domain == Domain::Sea
                && crate::culture::empire_bonus(
                    game,
                    unit.owner,
                    crate::culture::EmpireBonusKind::NavalOcean,
                ) != 0,
    })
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
            (is_water(plot) || plot.city.is_some() || passage)
                && (plot.terrain != Terrain::Ocean || capabilities.can_enter_ocean)
        }
        Domain::Land if is_water(plot) => {
            capabilities.can_embark
                && (plot.terrain != Terrain::Ocean || capabilities.can_enter_ocean)
        }
        _ => true,
    }
}

pub fn stacking_layer(class: UnitClass) -> u8 {
    match class {
        UnitClass::Religious => 2,
        UnitClass::Civilian | UnitClass::Support => 1,
        _ => 0,
    }
}

pub fn entry_blocks(
    mover_class: UnitClass,
    other_class: Option<UnitClass>,
    same_owner: bool,
    active_trader: bool,
    covert: bool,
) -> bool {
    !covert
        && !(stacking_layer(mover_class) == 0 && active_trader)
        && (!same_owner
            || other_class
                .is_some_and(|class| stacking_layer(class) == stacking_layer(mover_class)))
}

pub fn can_enter(rules: &Ruleset, game: &Game, id: UnitId, to: PlotId) -> bool {
    assess_entry(rules, game, id, to, false) == Entry::Open
}

#[derive(PartialEq, Eq)]
enum Entry {
    Open,
    KnownBlock,
    HiddenBlock,
}

/// Classify blockers against the same facts used to resolve the step. A known
/// obstruction takes precedence even if there is also a hidden obstruction.
fn assess_entry(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
    classify_hidden: bool,
) -> Entry {
    let Some(u) = game.units.get(id) else {
        return Entry::KnownBlock;
    };
    let Some(d) = rules.units.get(&u.kind) else {
        return Entry::KnownBlock;
    };
    let Some(p) = game.board.get(to) else {
        return Entry::KnownBlock;
    };
    let capabilities = movement_capabilities(rules, game, id);
    if crate::cliffs::blocked(rules, game, id, to)
        || d.domain == Domain::Land
            && !u.embarked
            && crate::bridges::deck(rules, game, u.plot)
            && !is_water(p)
            && !crate::bridges::land_edge(rules, game, u.plot, to)
        || d.domain == Domain::Sea && !crate::canals::naval_edge(rules, game, u.plot, to)
        || !crate::geography::passable(game, to)
        || crate::fortifications::blocks_entry(game, u.owner, to)
        || p.city
            .and_then(|id| game.cities.get(id))
            .is_some_and(|c| c.owner != u.owner)
        || !capabilities.is_some_and(|capabilities| {
            (capabilities.domain == Domain::Land
                && !u.embarked
                && crate::bridges::land_edge(rules, game, u.plot, to))
                || terrain_entry_allowed_with_passage(
                    &capabilities,
                    p,
                    crate::canals::naval_passage(rules, game, to),
                )
        })
        || !movement::border_permission(
            p.owner.is_none_or(|owner| owner == u.owner),
            p.owner.is_some_and(|owner| at_war(game, u.owner, owner)),
            p.owner.is_some_and(|owner| {
                crate::diplomacy::has_open_borders(rules, game, owner, u.owner)
            }),
            movement::ignores_closed_borders(&u.kind, d.class)
                || capabilities.is_some_and(|c| c.archaeologist_borders),
        )
    {
        return Entry::KnownBlock;
    }
    // Music Censorship is a foreign policy absent from the actor's view.
    let mut hidden =
        u.kind == "rock_band" && crate::rock_bands::may_enter(rules, game, id, to) == Some(false);
    if hidden && !classify_hidden {
        return Entry::KnownBlock;
    }
    for (other, v) in game.units.iter() {
        if other != id
            && v.plot == to
            && !(crate::bridges::deck(rules, game, to)
                && (d.domain == Domain::Land
                    && !crate::bridges::embarked_after(rules, game, u, to))
                    != crate::bridges::deck_unit(rules, &v.kind, v.embarked))
            && !crate::tactics::hostile_entry_allowed(rules, game, id, other)
            && entry_blocks(
                d.class,
                rules.units.get(&v.kind).map(|d| d.class),
                v.owner == u.owner,
                crate::trade::is_active_trader(game, other),
                v.kind == "spy",
            )
        {
            if !classify_hidden || crate::visibility::unit_visible(rules, game, u.owner, other) {
                return Entry::KnownBlock;
            }
            hidden = true;
        }
    }
    if hidden {
        Entry::HiddenBlock
    } else {
        Entry::Open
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
    r.technology
        .as_ref()
        .is_none_or(|k| player.technologies.contains(k))
        && r.civic.as_ref().is_none_or(|k| player.civics.contains(k))
        && r.resource
            .as_ref()
            .is_none_or(|k| player.resources.get(k).is_some_and(|n| *n > 0))
}
/// Ruleset price before game speed and city or owner modifiers.
pub fn production_cost(rules: &Ruleset, p: &Production) -> Option<i32> {
    match p {
        Production::Unit(k) => rules
            .units
            .get(&k.kind)
            .map(|d| crate::formation_production::production_cost(d.cost, k)),
        Production::Building(k) => rules.buildings.get(k).map(|d| d.cost),
        Production::District { kind, .. } => rules.districts.get(kind).map(|d| d.cost),
        Production::Wonder { kind, .. } => rules.wonders.get(kind).map(|d| d.cost),
        Production::Project(k) => rules
            .projects
            .get(k)
            .filter(|d| d.process.is_none())
            .map(|d| d.cost),
        Production::Repair(_) => None,
    }
}
pub fn district_adjacency(rules: &Ruleset, game: &Game, plot: PlotId, kind: &str) -> Yields {
    let Some(def) = rules.districts.get(kind) else {
        return Yields::ZERO;
    };
    let family = rules
        .unique_content
        .get(kind)
        .and_then(|u| u.replaces.as_deref())
        .unwrap_or(kind);
    let mut amount = crate::geography::district_adjacency(game, plot, family);
    for n in game.board.neighbors(plot) {
        let p = game.board.get(n).unwrap();
        amount += match family {
            "campus" | "holy_site" => {
                if p.terrain == Terrain::Mountain
                    && crate::geography::natural_wonder_at(game, n).is_none()
                {
                    100
                } else if crate::geography::natural_wonder_at(game, n).is_none()
                    && matches!(p.feature, Some(Feature::Rainforest | Feature::Woods))
                {
                    50
                } else {
                    0
                }
            }
            "commercial_hub" => {
                if p.river {
                    100
                } else {
                    0
                }
            }
            "harbor" => {
                if p.resource.is_some() {
                    100
                } else {
                    0
                }
            }
            "industrial_zone" => {
                if p.improvement
                    .as_ref()
                    .is_some_and(|i| matches!(i.kind.as_str(), "mine" | "quarry"))
                {
                    100
                } else {
                    0
                }
            }
            "theater_square" if p.wonder.is_some() => 100,
            _ => 0,
        };
        if p.district.is_some() {
            amount += 50;
        }
    }
    let base = def.adjacency.scale_percent(amount);
    let base = if let Some(d) = game
        .board
        .get(plot)
        .and_then(|p| p.district)
        .and_then(|id| game.districts.get(id))
    {
        base.scale_percent(
            100 + crate::diplomacy::citystate_adjacency_percent(game, d.city, family),
        )
    } else {
        base
    };
    let bonus = game
        .board
        .get(plot)
        .and_then(|p| p.district)
        .and_then(|id| game.districts.get(id))
        .map_or(Yields::ZERO, |d| {
            crate::diplomacy::adjacency_bonus(game, d.city, family, base)
        });
    let mut adjacency =
        base + bonus + crate::ordinary_content::extra_district_adjacency(rules, game, plot, family);
    if let Some(player) = game
        .board
        .get(plot)
        .and_then(|p| p.owner)
        .and_then(|id| game.players.get(id))
    {
        if family == "holy_site" {
            let pantheon = player.pantheon.as_deref();
            adjacency.faith += game
                .board
                .neighbors(plot)
                .iter()
                .filter(|id| {
                    game.board.get(**id).is_some_and(|p| match pantheon {
                        Some("sacred_path") => p.feature == Some(Feature::Rainforest),
                        Some("dance_of_the_aurora") => p.terrain == Terrain::Tundra,
                        Some("desert_folklore") => p.terrain == Terrain::Desert,
                        _ => false,
                    })
                })
                .count() as i32
                * 100;
        }
        adjacency =
            crate::civilization::traits::district_adjacency(rules, game, plot, kind, adjacency);
        let owner = game.board.get(plot).and_then(|p| p.owner).unwrap();
        let city = game
            .board
            .get(plot)
            .and_then(|p| p.district)
            .and_then(|id| game.districts.get(id))
            .and_then(|d| game.cities.get(d.city));
        let mut context = city.map_or_else(
            || Context {
                technologies: Some(&player.technologies),
                civics: Some(&player.civics),
                at_war: game.players.ids().any(|id| at_war(game, owner, id)),
                ..Context::default()
            },
            |city| city_context(game, city),
        );
        context.district = Some(family);
        context.terrain = game.board.get(plot).map(|p| p.terrain);
        let mut percent =
            crate::ordinary_content::district_adjacency_percent(rules, game, owner, family);
        for modifier in modifiers(rules, game, owner, city) {
            if modifier.target == Target::City
                && modifier.condition.matches(&context)
                && let Effect::DistrictAdjacencyPercent {
                    district,
                    percent: amount,
                } = &modifier.effect
                && district == family
            {
                percent += amount;
            }
        }
        adjacency = adjacency.scale_percent(100 + percent);
        adjacency +=
            crate::ordinary_content::adjacency_conversion(rules, game, owner, family, adjacency);
    }
    adjacency
}
pub fn can_place_district(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    plot: PlotId,
    kind: &str,
) -> Result<(), String> {
    construction::truth_can_place_district(rules, game, city, plot, kind)
}
#[derive(Clone, Copy)]
enum AcquisitionMethod {
    Production,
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

pub(crate) fn selection_payment(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
) -> Result<Option<crate::unit_economy::ResourcePayment>, String> {
    construction::truth_selection_payment(rules, game, city, item)
}

pub(crate) fn purchase_assessment(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
    faith: bool,
) -> Result<construction::AcquisitionAssessment, String> {
    construction::truth_purchase_assessment(rules, game, city, item, faith)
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
pub(crate) fn modifiers<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    city: Option<&'a City>,
) -> Vec<&'a Modifier> {
    let Some(player) = game.players.get(owner) else {
        return Vec::new();
    };
    let mut result: Vec<_> = player.modifiers.iter().collect();
    result.extend(civilization::modifiers(rules, player));
    if let Some(government) = player
        .active_government()
        .and_then(|key| rules.governments.get(key))
    {
        result.extend(government.modifiers.iter());
    }
    for policy in crate::ordinary_content::active_policy_keys(rules, game, owner) {
        if let Some(p) = rules.policies.get(policy) {
            result.extend(p.modifiers.iter());
        }
    }
    // Empire effects apply once per source; local effects stay with their owning city.
    let relevant = |source: &City, m: &&Modifier| {
        matches!(m.target, Target::Player | Target::Unit)
            || city.is_some_and(|requested| requested.plot == source.plot)
    };
    for (_, source) in game.cities.iter().filter(|(_, c)| c.owner == owner) {
        result.extend(source.modifiers.iter().filter(|m| relevant(source, m)));
        for id in &source.districts {
            if let Some(d) = game
                .districts
                .get(*id)
                .filter(|d| crate::production::district_operational(d))
            {
                for key in d.operating_buildings() {
                    if let Some(b) = rules.buildings.get(key) {
                        result.extend(b.modifiers.iter().filter(|m| relevant(source, m)));
                    }
                }
            }
        }
    }
    for (kind, id) in &game.world.wonders {
        if let Some(source) = game.cities.get(*id).filter(|c| c.owner == owner)
            && let Some(w) = rules.wonders.get(kind)
        {
            result.extend(w.modifiers.iter().filter(|m| relevant(source, m)));
        }
    }
    if let Some(religion) = player.religion.and_then(|id| game.world.religions.get(id)) {
        for belief in &religion.beliefs {
            if let Some(b) = rules.beliefs.get(belief) {
                result.extend(b.modifiers.iter());
            }
        }
    }
    result
}
pub(crate) fn class_key(class: UnitClass) -> &'static str {
    match class {
        UnitClass::Melee => "melee",
        UnitClass::Ranged => "ranged",
        UnitClass::AntiCavalry => "anti_cavalry",
        UnitClass::LightCavalry => "light_cavalry",
        UnitClass::HeavyCavalry => "heavy_cavalry",
        UnitClass::Siege => "siege",
        UnitClass::Recon => "recon",
        UnitClass::NavalMelee => "naval_melee",
        UnitClass::NavalRanged => "naval_ranged",
        UnitClass::NavalRaider => "naval_raider",
        UnitClass::NavalCarrier => "naval_carrier",
        UnitClass::GiantDeathRobot => "giant_death_robot",
        UnitClass::AirFighter => "air_fighter",
        UnitClass::AirBomber => "air_bomber",
        UnitClass::Civilian => "civilian",
        UnitClass::Religious => "religious",
        UnitClass::Support => "support",
    }
}

/// Find the first unoccupied deployment slot in deterministic city/neighbor order.
pub fn deployment_plot(rules: &Ruleset, game: &Game, city: CityId, key: &str) -> Option<PlotId> {
    construction::truth_deployment(rules, game, city, key)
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
            unit.owner == actor && rules.units.get(&unit.kind).is_some_and(|def| def.can_trade)
        })
        .count()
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
        rules.civics.contains_key("foreign_trade") && player.civics.contains("foreign_trade"),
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
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let Some(p) = c.production.as_ref() else {
        return base;
    };
    let Some(player) = game.players.get(c.owner) else {
        return 0;
    };
    if let Production::Unit(key) = p {
        return crate::production_rules::adapter::unit_order_production_rate(
            rules, game, city, key, base,
        );
    }
    let mut context = city_context(game, c);
    if let Production::District { kind, .. } = p {
        context.district = Some(
            rules
                .unique_content
                .get(kind)
                .and_then(|u| u.replaces.as_deref())
                .unwrap_or(kind),
        );
    }
    let mut percent =
        crate::civilization::traits::contextual_production_percent(rules, game, city, p)
            + crate::congress::production_percent(rules, game, p)
            + match p {
                Production::Project(key)
                    if crate::space_race::SpaceProject::from_key(key).is_some() =>
                {
                    crate::congress::space_production_bonus(game, c.owner)
                }
                _ => 0,
            }
            + civilization::production_percent(rules, player, p)
            + crate::diplomacy::production_percent(game, city, p)
            + crate::religion::production_bonus(rules, game, city, p)
            + crate::culture::production_percent(rules, game, city, p)
            + crate::ordinary_content::production_percent(rules, game, city, p)
            + crate::government::abilities(rules, game, c.owner).map_or(0, |a| match p {
                Production::District { .. } => a.district_production_percent,
                Production::Wonder { .. } => a.wonder_production_percent,
                _ => 0,
            })
            + match p {
                Production::Building(_) => crate::culture::corporation_city_bonus(
                    game,
                    city,
                    crate::culture::IndustryBonus::Buildings,
                ),
                _ => 0,
            }
            + crate::environment::production_percent(rules, game, c.owner, p)
            + crate::diplomacy::citystate_production_percent(game, city, p)
            + match p {
                Production::District { plot, .. } | Production::Wonder { plot, .. } => {
                    crate::geography::production_bonus(game, *plot)
                }
                _ => 0,
            };
    for m in modifiers(rules, game, c.owner, Some(c)) {
        if m.target == Target::City
            && matches!(m.condition, crate::modifier::Condition::District(_))
            && m.condition.matches(&context)
            && let Effect::ProductionPercent(v) = m.effect
        {
            percent += v;
        }
    }
    if matches!(p, Production::Project(_)) {
        let completions = crate::research::ResearchKind::Technology.repeatable_completions(player);
        let bonus = (5 * completions).min(i32::MAX as u64) as i32;
        percent = percent.saturating_add(bonus).saturating_add(
            crate::government::abilities(rules, game, c.owner)
                .map_or(0, |a| a.project_production_percent),
        );
    }
    apply_percent(base, percent)
}

/// Remaining price after era pricing and the item's current investment.
pub fn research_cost(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    key: &str,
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
    let cost = production_cost_basis(rules, game, city, item)?;
    let scaled = match item {
        Production::Unit(_) | Production::Wonder { .. } => true,
        Production::District { kind, plot, .. } => {
            crate::production::placed_district(game, city, kind, *plot)
                .and_then(|id| game.districts.get(id))
                .map_or_else(
                    || !crate::district_pricing::uses_late_start_prices(game.world.start_era),
                    |district| !district.construction_cost_is_fixed,
                )
        }
        Production::Building(key) => key != "flood_barrier",
        Production::Project(_) => !crate::fortifications::recovery(rules, item),
        Production::Repair(_) => false,
    };
    Some(if scaled {
        scale_production_cost(cost, crate::environment::speed_percent(game))
    } else {
        cost
    })
}

fn scale_production_cost(cost: i32, percent: u32) -> i32 {
    if cost <= 0 {
        return cost;
    }
    (i64::from(cost) * i64::from(percent) / 100).clamp(1, i64::from(i32::MAX)) as i32
}

/// Current cost before game speed. District sites retain this basis for repairs and purchases.
pub(crate) fn production_cost_basis(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
) -> Option<i32> {
    if crate::fortifications::recovery(rules, item) {
        return Some(crate::fortifications::remaining_work(rules, game, city));
    }
    if let Production::Repair(target) = item {
        crate::tactics::repair_cost(rules, game, city, target)
    } else if matches!(item, Production::Building(k) if k == "flood_barrier") {
        game.cities.get(city)?;
        Some(crate::environment::flood_barrier_cost(game, city))
    } else if let Production::District { kind, plot, .. } = item {
        if let Some(id) = crate::production::placed_district(game, city, kind, *plot) {
            Some(game.districts.get(id)?.construction_cost)
        } else {
            crate::city_economy::district_cost(rules, game, city, kind)
        }
    } else if let Production::Unit(key) = item {
        let owner = game.cities.get(city)?.owner;
        Some(apply_percent(
            production_cost(rules, item)?,
            crate::ordinary_content::unit_production_cost_percent(rules, game, owner, key.as_str()),
        ))
    } else if let Production::Project(key) = item
        && rules.projects.get(key)?.district_economy.is_some()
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
    if !c.territory.contains(&plot)
        || game
            .board
            .get(plot)
            .is_none_or(|p| p.owner != Some(c.owner))
    {
        return Yields::ZERO;
    }
    if crate::air::fallout_at(game, plot) || crate::environment::flood_at(game, plot) {
        return Yields::ZERO;
    }
    let base = tile_yields_inner(rules, game, plot, flight)
        + crate::diplomacy::citystate_plot_yields(rules, game, city, plot)
        + crate::diplomacy::special_improvement_yields(rules, game, city, plot);
    crate::ordinary_content::plot_yields_from_base(rules, game, city, plot, base)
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
    let base = crate::civilization::complete::purchase_percent(rules, game, city, item, faith);
    let discount = if matches!(item, Production::Unit(k) if rules.units.get(k.as_str()).is_some_and(|d| d.domain == Domain::Land && !matches!(d.class, UnitClass::Civilian | UnitClass::Religious)))
    {
        crate::diplomacy::citystate_unit_purchase_discount(game, city)
    } else {
        0
    };
    let owner = game.cities.get(city).map(|c| c.owner);
    let ordinary = owner.map_or(0, |actor| {
        crate::ordinary_content::purchase_percent(rules, game, actor, item)
    });
    let government = owner.map_or(0, |actor| {
        crate::government::purchase_discount(rules, game, actor, faith)
    });
    let percent = (base - discount + ordinary - government).max(0);
    let policy_cost = match (owner, item) {
        (Some(actor), Production::Unit(key)) => {
            crate::ordinary_content::unit_production_cost_percent(rules, game, actor, key.as_str())
        }
        _ => 0,
    };
    apply_percent(percent, policy_cost)
}

pub fn faith_purchase_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    item: &Production,
) -> bool {
    crate::civilization::complete::faith_purchase_allowed(rules, game, actor, item)
        || crate::ordinary_content::faith_purchase_allowed(rules, game, actor, item)
        || matches!(item, Production::Building(k) if rules.buildings.get(k).is_some_and(|d| crate::diplomacy::citystate_faith_building_purchase(game, actor, &d.district)))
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
    game.cities.get(city).filter(|c| c.owner == actor)?;
    game.players.get(actor)?;
    if faith && let Production::Unit(kind) = item {
        match kind.as_str() {
            "naturalist" => return Some(crate::culture::naturalist_cost(rules, game, actor)),
            "rock_band" => return Some(crate::rock_bands::purchase_cost(rules, game, actor)),
            _ => {}
        }
    }
    if faith
        && let Production::Unit(kind) = item
        && rules
            .units
            .get(kind.as_str())
            .is_some_and(|d| d.class == UnitClass::Religious || kind.kind == "warrior_monk")
    {
        return crate::religion::purchase_cost(rules, game, city, kind.as_str());
    }
    let base = match item {
        Production::Unit(kind) => {
            let d = rules.units.get(kind.as_str())?;
            let mut cost =
                crate::environment::purchase_cost(game, actor, d, faith).or_else(|| {
                    (faith && faith_purchase_allowed(rules, game, actor, item))
                        .then(|| d.cost.saturating_mul(2))
                })?;
            if !matches!(
                d.class,
                UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
            ) {
                cost = apply_percent(
                    cost,
                    crate::congress::purchase_percent(game, if faith { "faith" } else { "gold" }),
                );
            }
            crate::formation_production::purchase_cost(cost, kind)
        }
        Production::Building(kind) => {
            let d = rules.buildings.get(kind)?;
            if faith {
                if !crate::religion::allows_building_faith_purchase(rules, game, city, kind)
                    && !faith_purchase_allowed(rules, game, actor, item)
                {
                    return None;
                }
                let cost = d.cost.saturating_mul(2);
                let discount =
                    crate::diplomacy::citystate_building_faith_discount(game, actor, kind);
                apply_percent(cost, -discount)
            } else if d.gold_cost > 0 {
                d.gold_cost
            } else {
                return None;
            }
        }
        Production::District { .. } => {
            use crate::engine::Currency;
            let currency = if faith {
                Currency::Faith
            } else {
                Currency::Gold
            };
            return construction::truth_district_purchase_cost(rules, game, city, item, currency);
        }
        _ => return None,
    };
    // Ordinary unit/building definitions are Standard-speed currency prices.
    // Preserve their existing modifier/formation rounding before scaling; the
    // specialized purchase formulas above retain their own speed rules.
    let cost = (i64::from(base) * i64::from(purchase_percent(rules, game, city, item, faith))
        / 100)
        .clamp(0, i64::from(i32::MAX));
    Some(
        (cost * i64::from(crate::environment::speed_percent(game)) / 100)
            .clamp(0, i64::from(i32::MAX)) as i32,
    )
}

/// Amenities from the owner's available luxury types, allocated by city need.
pub fn luxury_amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    luxury_amenities_for_city(rules, game, c.owner, city, None)
}

fn luxury_amenities_for_city(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    requested: CityId,
    requested_balance: Option<AmenityBalance>,
) -> i32 {
    let mut resources = crate::resources::luxury_availability(rules, game, owner);
    for key in crate::diplomacy::amenity_resource_keys(rules, game, owner) {
        resources.entry(key).or_insert(1);
    }
    if resources.is_empty() {
        return 0;
    }
    let owned_cities = || game.cities.iter().filter(|(_, c)| c.owner == owner);
    let city_count = owned_cities().count();
    let mut universal = 0_i32;
    let mut cities = None;
    // Resource keys and CityIds define stable ordering when public rules leave a choice.
    for (key, count) in resources {
        let capacity = rules.resources.get(&key).map_or(0, |d| d.amenity_cities) as usize;
        let amount = 1_i32.saturating_add(crate::congress::luxury_amenity_delta(game, &key, count));
        if capacity == 0 || amount == 0 {
            continue;
        }
        if capacity >= city_count {
            universal = universal.saturating_add(amount);
            continue;
        }
        // Calculate non-luxury balances only when cities compete for a resource.
        let cities = cities.get_or_insert_with(|| {
            owned_cities()
                .map(|(id, city)| {
                    let balance = requested_balance
                        .filter(|_| id == requested)
                        .unwrap_or_else(|| non_luxury_amenities(rules, game, id, city));
                    (id, balance, 0_i32)
                })
                .collect::<Vec<_>>()
        });
        let (recipients, _, _) =
            cities.select_nth_unstable_by_key(capacity, |&(id, balance, allocated)| {
                (
                    balance.with_luxuries(universal.saturating_add(allocated)),
                    id,
                )
            });
        for (_, _, allocated) in recipients {
            *allocated = allocated.saturating_add(amount);
        }
    }
    let allocated = cities
        .and_then(|cities| cities.into_iter().find(|&(id, _, _)| id == requested))
        .map_or(0, |(_, _, allocated)| allocated);
    universal.saturating_add(allocated)
}

/// Contextual eligibility; generated Future Era prerequisites are authoritative.
pub fn can_research(rules: &Ruleset, game: &Game, owner: PlayerId, key: &str, civic: bool) -> bool {
    game.players.get(owner).is_some_and(|p| {
        crate::research::ResearchKind::from_civic(civic).available(rules, game, p, key)
    })
}

pub(crate) use construction::truth_can_construct_building;

/// Percentage points applied once to recurring empire Science, never one-off credits.
/// City-local output (including Taruga/Pingala/local Kilwa) is composed first.
pub fn recurring_science_percent(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    let Some(p) = game.players.get(actor) else {
        return 0;
    };
    let context = Context {
        technologies: Some(&p.technologies),
        civics: Some(&p.civics),
        at_war: game.players.ids().any(|id| at_war(game, actor, id)),
        ..Context::default()
    };
    let definitions: i64 = modifiers(rules, game, actor, None)
        .into_iter()
        .filter(|m| m.target == Target::Player && m.condition.matches(&context))
        .filter_map(|m| match m.effect {
            Effect::YieldPercent(y) => Some(i64::from(y.science)),
            _ => None,
        })
        .sum();
    let babylon = if civilization::traits::has(rules, p, civilization::traits::Trait::EnumaAnuEnlil)
    {
        -50
    } else {
        0
    };
    let geneva = if !game
        .diplomacy
        .relations
        .iter()
        .any(|(&k, r)| r.at_war && (k >> 32 == u64::from(actor.0) || k as u32 == actor.0))
        && crate::diplomacy::has_suzerain_ability(
            game,
            actor,
            crate::diplomacy::SuzerainAbility::Geneva,
        ) {
        15
    } else {
        0
    };
    (definitions
        + i64::from(babylon)
        + i64::from(geneva)
        + i64::from(crate::ordinary_content::kilwa_empire_science_percent(
            rules, game, actor,
        ))
        + i64::from(crate::diplomacy::alliance_science_percent(game, actor))
        + i64::from(crate::ordinary_content::policy_empire_science_percent(
            rules, game, actor,
        ))
        + i64::from(crate::setup::game_difficulty::modifiers(game, actor).science_culture_faith))
    .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// Deterministic profile: clamp the aggregate hundredths at zero, apply the additive empire
/// factor once, truncate toward zero, then saturate. No persistent derived ledger.
pub fn apply_recurring_science(science: i64, percent: i32) -> i32 {
    (science
        .max(0)
        .saturating_mul((100i64 + i64::from(percent)).max(0))
        / 100)
        .clamp(0, i64::from(i32::MAX)) as i32
}

/// Current-state recurring Science preview uses the settlement's calculation boundary.
/// Earlier upkeep/environment changes can change the inputs before settlement freezes them.
/// `city_yields` exposes city-local output before these empire modifiers.
pub fn player_recurring_science(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    let Some(p) = game.players.get(actor) else {
        return 0;
    };
    let cities: i64 = p
        .cities
        .iter()
        .map(|id| i64::from(city_yields(rules, game, *id).science))
        .sum();
    let raw = cities
        + i64::from(crate::ordinary_content::policy_recurring_yields(rules, game, actor).science)
        + i64::from(crate::religion::founder_recurring_yields(rules, game, actor).science)
        + i64::from(crate::civilization::complete::recurring_science(
            rules, game, actor,
        ));
    p.generated_income(apply_recurring_science(
        raw,
        recurring_science_percent(rules, game, actor),
    ))
}

/// Additive national recurring Culture policy factor; local border growth is unaffected.
pub fn recurring_culture_percent(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    crate::ordinary_content::policy_empire_culture_percent(rules, game, actor)
        .saturating_add(crate::setup::game_difficulty::modifiers(game, actor).science_culture_faith)
}

/// Clamp aggregate hundredths, apply the national factor once, truncate, then saturate.
pub fn apply_recurring_culture(culture: i64, percent: i32) -> i32 {
    apply_recurring_science(culture, percent)
}

/// Pure current-state preview; upkeep may change inputs before settlement freezes them.
pub fn player_recurring_culture(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    let Some(p) = game.players.get(actor) else {
        return 0;
    };
    let cities: i64 = p
        .cities
        .iter()
        .map(|id| i64::from(city_yields(rules, game, *id).culture))
        .sum();
    let raw = cities
        + i64::from(crate::ordinary_content::policy_recurring_yields(rules, game, actor).culture)
        + i64::from(crate::religion::founder_recurring_yields(rules, game, actor).culture)
        + i64::from(crate::civilization::complete::recurring_culture(
            rules, game, actor,
        ));
    p.generated_income(apply_recurring_culture(
        raw,
        recurring_culture_percent(rules, game, actor),
    ))
}
