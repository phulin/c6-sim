//! Derived gameplay values. All queries are pure and consume no RNG.
pub mod construction;
use crate::civilization::{self, ContentKind};
use crate::modifier::{Context, Effect, Modifier, Target};
use crate::{ids::*, model::*, rules::*, yields::Yields};

pub fn is_water(plot: &Plot) -> bool {
    matches!(plot.terrain, Terrain::Coast | Terrain::Ocean)
}
pub fn is_passable_land(plot: &Plot) -> bool {
    !is_water(plot) && plot.terrain != Terrain::Mountain
}

pub fn workable_plots(game: &Game, city: CityId) -> Vec<PlotId> {
    workable_plots_inner(game, city, false)
}
pub fn workable_plots_with_rules(rules: &Ruleset, game: &Game, city: CityId) -> Vec<PlotId> {
    let mountains = game
        .cities
        .get(city)
        .and_then(|c| game.players.get(c.owner))
        .is_some_and(|p| crate::civilization::traits::can_work_mountains(rules, p));
    workable_plots_inner(game, city, mountains)
}
fn workable_plots_inner(game: &Game, city: CityId, mountains: bool) -> Vec<PlotId> {
    let Some(city) = game.cities.get(city) else {
        return Vec::new();
    };
    city.territory
        .iter()
        .copied()
        .filter(|p| {
            game.board.distance(city.plot, *p).is_some_and(|d| d <= 3)
                && game
                    .board
                    .get(*p)
                    .is_some_and(|p| workable_plot_from_facts(city.owner, p, mountains))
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
            .is_some_and(|i| i.kind == "nazca_line")
}

pub fn housing(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let city_id = city;
    let Some(city) = game.cities.get(city) else {
        return 0;
    };
    let Some(plot) = game.board.get(city.plot) else {
        return 0;
    };
    let coastal = game
        .board
        .neighbors(city.plot)
        .iter()
        .any(|p| game.board.get(*p).is_some_and(is_water));
    let mut total = if plot.river || crate::geography::freshwater(game, city.plot) {
        5
    } else if coastal {
        3
    } else {
        2
    };
    total += crate::diplomacy::citystate_housing(game, city_id, total);
    total += crate::diplomacy::special_improvement_housing(game, city_id);
    total += crate::culture::corporation_housing(game, city_id);
    total += city.housing_bonus;
    total += crate::city_economy::improvement_housing_hundredths(rules, game, city_id) / 100;
    for id in &city.districts {
        if let Some(d) = game.districts.get(*id)
            && !d.pillaged
        {
            total += rules.districts.get(&d.kind).map_or(0, |d| d.housing);
            for b in &d.buildings {
                total += rules.buildings.get(b).map_or(0, |b| b.housing);
            }
        }
    }
    for (kind, id) in &game.world.wonders {
        if game.cities.get(*id).is_some_and(|c| c.plot == city.plot) {
            total += rules.wonders.get(kind).map_or(0, |d| d.housing);
        }
    }
    let context = city_context(game, city);
    for m in modifiers(rules, game, city.owner, Some(city)) {
        if m.target == Target::City
            && m.condition.matches(&context)
            && let Effect::Housing(v) = m.effect
        {
            total += v;
        }
    }
    total
        + crate::civilization::traits::housing(rules, game, city_id)
        + crate::diplomacy::city_housing(rules, game, city_id)
        + crate::religion::housing(rules, game, city_id)
        + crate::ordinary_content::housing(rules, game, city_id)
}
pub fn amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let city_id = city;
    let Some(city) = game.cities.get(city) else {
        return 0;
    };
    let mut total = city.amenities_bonus;
    total += luxury_amenities(rules, game, city_id);
    for id in &city.districts {
        if let Some(d) = game.districts.get(*id)
            && !d.pillaged
        {
            total += rules.districts.get(&d.kind).map_or(0, |d| d.amenities);
            for b in &d.buildings {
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
    let context = city_context(game, city);
    for m in modifiers(rules, game, city.owner, Some(city)) {
        if m.target == Target::City
            && m.condition.matches(&context)
            && let Effect::Amenities(v) = m.effect
        {
            total += v;
        }
    }
    total
        + crate::geography::city_amenities(game, city_id)
        + crate::diplomacy::city_amenities(rules, game, city_id)
        + crate::civilization::traits::amenities(rules, game, city_id)
        + crate::religion::amenities(rules, game, city_id)
        + crate::environment::city_amenities(rules, game, city_id)
        + crate::ordinary_content::amenities(rules, game, city_id)
        + crate::diplomacy::citystate_amenities(game, city_id)
        + crate::diplomacy::special_improvement_amenities(game, city_id)
        + crate::culture::regional_bonuses(game, city_id).1
        - (city.population.saturating_sub(1) / 2) as i32
}

pub fn zone_of_control(rules: &Ruleset, game: &Game, owner: PlayerId, plot: PlotId) -> bool {
    game.units.iter().any(|(_, u)| {
        u.owner != owner
            && at_war(game, owner, u.owner)
            && game.board.neighbors(u.plot).contains(&plot)
            && rules
                .units
                .get(&u.kind)
                .is_some_and(|d| d.melee > 0 && !matches!(d.domain, Domain::Air))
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
    if let Some(r) = p.resource.as_ref().and_then(|k| rules.resources.get(k)) {
        y += r.yields;
    }
    if let Some(i) = &p.improvement
        && !i.pillaged
        && let Some(def) = rules.improvements.get(&i.kind)
    {
        y += def.yields;
    }
    if p.city.is_some() {
        y.food = y.food.max(200);
        y.production = y.production.max(100);
    } else if p.district.is_some() || p.wonder.is_some() {
        return Yields::ZERO;
    }
    if let Some(player) = p.owner.and_then(|id| game.players.get(id)) {
        y += civilization::plot_yields(rules, player, p);
        y += crate::standard_rules::improvement_yield_bonus(player, p);
        y += crate::religion::plot_yields(rules, game, p.owner.unwrap(), plot);
    }
    y += crate::culture::corporation_tile_yields(game, plot);
    y += crate::geography::tile_yields(rules, game, plot);
    y += crate::environment::plot_yield_adjustment(game, plot);
    y += crate::civilization::traits::contextual_plot_yields(rules, game, plot);
    y
}
pub fn city_yields(rules: &Ruleset, game: &Game, id: CityId) -> Yields {
    let Some(c) = game.cities.get(id) else {
        return Yields::ZERO;
    };
    let mut y = worked_plot_yields(rules, game, id, c.plot);
    for p in crate::city_economy::citizen_tiles(rules, game, id) {
        y += worked_plot_yields(rules, game, id, p);
    }
    y += crate::city_economy::specialist_yields(rules, game, id);
    y.science += (c.population as i32) * 50;
    y.culture += (c.population as i32) * 30;
    for id in &c.districts {
        if let Some(d) = game.districts.get(*id)
            && !d.pillaged
        {
            if let Some(def) = rules.districts.get(&d.kind) {
                y += def.base_yields;
            }
            y += district_adjacency(rules, game, d.plot, &d.kind);
            for b in &d.buildings {
                if let Some(def) = rules.buildings.get(b) {
                    let family = rules
                        .unique_content
                        .get(&d.kind)
                        .and_then(|u| u.replaces.as_deref())
                        .unwrap_or(&d.kind);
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
    for (wonder, city) in &game.world.wonders {
        if *city == id
            && let Some(d) = rules.wonders.get(wonder)
        {
            y += d.yields;
        }
    }
    for (_, route) in game.trade_routes.iter() {
        if route.origin == id {
            y += trade_route_yields(rules, game, route);
        }
    }
    y += crate::trade::incoming_yields(game, id);
    y += crate::diplomacy::citystate_extra_city_yields(rules, game, id);
    y += crate::religion::city_yields(rules, game, id);
    y += crate::ordinary_content::city_yields(rules, game, id);
    y += crate::civilization::traits::city_yields(rules, game, id);
    y += crate::culture::city_yields(rules, game, id);
    y += crate::environment::city_yield_adjustment(rules, game, id);
    let context = city_context(game, c);
    let mut percent = crate::civilization::traits::city_yield_percent_by_type(rules, game, id)
        + crate::ordinary_content::city_yield_percent(rules, game, id);
    percent.science +=
        crate::culture::corporation_city_bonus(game, id, crate::culture::IndustryBonus::Science);
    percent.culture +=
        crate::culture::corporation_city_bonus(game, id, crate::culture::IndustryBonus::Culture);
    percent.gold +=
        crate::culture::corporation_city_bonus(game, id, crate::culture::IndustryBonus::Gold);
    percent.faith +=
        crate::culture::corporation_city_bonus(game, id, crate::culture::IndustryBonus::Faith);
    percent.science += crate::diplomacy::citystate_science_percent(rules, game, id)
        + crate::diplomacy::alliance_science_percent(game, c.owner);
    for m in modifiers(rules, game, c.owner, Some(c)) {
        if m.target == Target::City && m.condition.matches(&context) {
            match m.effect {
                Effect::FlatYields(v) => y += v,
                Effect::YieldPercent(v) => percent += v,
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
    let y = crate::diplomacy::modify_city_yields(game, id, y)
        .scale_percent(100 + crate::civilization::traits::city_yield_percent(rules, game, id));
    let happiness = match amenities(rules, game, id) {
        n if n >= 5 => 20,
        3..=4 => 10,
        -2..=-1 => -10,
        -4..=-3 => -20,
        n if n <= -5 => -40,
        _ => 0,
    };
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
    if let Some(Production::Project(key)) = &c.production
        && let Some(process) = rules.projects.get(key).and_then(|d| d.process)
    {
        let production = production_yield(rules, game, id, y.production);
        match process {
            ProjectProcess::Food => y.food += production / 2,
            ProjectProcess::Faith => y.faith += production / 2,
            ProjectProcess::Gold => y.gold += production,
        }
        y.production = 0;
    }
    crate::civilization::complete::final_city_yields(rules, game, id, y)
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct UnitStats {
    pub melee: i32,
    pub ranged: i32,
    pub bombard: i32,
    pub movement: i32,
    pub range: u32,
    pub sight: u32,
}
pub fn unit_stats(rules: &Ruleset, game: &Game, id: UnitId) -> Option<UnitStats> {
    let mut own = unescorted_unit_stats(rules, game, id)?;
    if let Some(peer) = crate::tactics::escort(game, id)
        && let Some(other) = unescorted_unit_stats(rules, game, peer)
    {
        own.movement = if crate::tactics::has(game, id, "escort_mobility") {
            own.movement
        } else if crate::tactics::has(game, peer, "escort_mobility") {
            other.movement
        } else {
            own.movement.min(other.movement)
        };
    }
    Some(own)
}

fn unescorted_unit_stats(rules: &Ruleset, game: &Game, id: UnitId) -> Option<UnitStats> {
    let unit = game.units.get(id)?;
    let d = rules.units.get(&unit.kind)?;
    let melee =
        crate::diplomacy::unit_melee_override(game, &unit.kind, unit.owner).unwrap_or(d.melee);
    let wound_reduction: i32 = crate::ordinary_content::active_policy_effects(game, unit.owner)
        .filter_map(|effect| {
            if let crate::ordinary_content::PolicyEffect::InjuryPenaltyReduction(percent) = effect {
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
    let mut strength = aura_strength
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
    movement += aura_movement
        + crate::diplomacy::levied_movement_bonus(game, id)
        + retired_movement
        + crate::civilization::complete::movement_bonus(rules, game, id)
        + crate::geography::movement_bonus(game, id)
        + crate::environment::naval_movement_bonus(rules, game, id)
        + crate::tactics::movement_bonus(rules, game, id)
        + crate::environment::unit_movement_bonus(game, unit.owner, &unit.kind)
        + crate::rock_bands::movement_bonus(game, id)
        + crate::religion::movement_bonus(game, unit)
        + crate::ordinary_content::unit_movement_bonus(rules, game, id);
    let policy_range = if d.ranged > 0 || d.bombard > 0 {
        crate::ordinary_content::active_policy_effects(game, unit.owner)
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
        movement: movement.max(1),
        range: d.range
            + policy_range
            + crate::tactics::range_bonus(rules, game, id)
            + if d.class == UnitClass::Siege {
                crate::tactics::siege_range_bonus(game, id)
            } else {
                0
            },
        sight: d.sight
            + crate::civilization::complete::sight_bonus(rules, game, id)
            + crate::tactics::sight_bonus(game, id)
            + if d.domain == Domain::Sea {
                crate::culture::empire_bonus(
                    game,
                    unit.owner,
                    crate::culture::EmpireBonusKind::NavalSight,
                )
                .max(0) as u32
            } else {
                0
            },
    })
}
/// Own-unit capabilities, independent of destination knowledge or occupancy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MovementCapabilities {
    pub domain: Domain,
    pub can_embark: bool,
    pub can_enter_ocean: bool,
}

/// Reads only the unit's definition and its owner's technology and earned abilities.
pub fn movement_capabilities(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
) -> Option<MovementCapabilities> {
    let unit = game.units.get(id)?;
    let definition = rules.units.get(&unit.kind)?;
    let player = game.players.get(unit.owner)?;
    let robot = definition.class == UnitClass::GiantDeathRobot;
    Some(MovementCapabilities {
        domain: definition.domain,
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
    if plot.terrain == Terrain::Mountain {
        return false;
    }
    match capabilities.domain {
        Domain::Sea => {
            (is_water(plot) || plot.city.is_some())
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
    let Some(u) = game.units.get(id) else {
        return false;
    };
    let Some(d) = rules.units.get(&u.kind) else {
        return false;
    };
    let Some(p) = game.board.get(to) else {
        return false;
    };
    if !crate::geography::passable(game, to)
        || p.city
            .and_then(|id| game.cities.get(id))
            .is_some_and(|c| c.owner != u.owner)
    {
        return false;
    }
    let Some(capabilities) = movement_capabilities(rules, game, id) else {
        return false;
    };
    if !terrain_entry_allowed(&capabilities, p) {
        return false;
    }
    let free_borders = d.class == UnitClass::Religious && u.kind != "inquisitor"
        || crate::rock_bands::may_enter(game, id, to) == Some(true);
    if crate::rock_bands::may_enter(game, id, to) == Some(false) {
        return false;
    }
    if !free_borders
        && p.owner.is_some_and(|owner| {
            owner != u.owner
                && !at_war(game, u.owner, owner)
                && !crate::diplomacy::has_open_borders(game, owner, u.owner)
        })
    {
        return false;
    }
    !game.units.iter().any(|(other, v)| {
        other != id
            && v.plot == to
            && !crate::tactics::hostile_entry_allowed(rules, game, id, other)
            && entry_blocks(
                d.class,
                rules.units.get(&v.kind).map(|d| d.class),
                v.owner == u.owner,
                crate::trade::is_active_trader(game, other),
                v.kind == "spy",
            )
    })
}
pub fn movement_cost(rules: &Ruleset, game: &Game, id: UnitId, to: PlotId) -> Result<i32, String> {
    let own = unescorted_movement_cost(rules, game, id, to)?;
    if let Some(peer) = crate::tactics::escort(game, id) {
        return Ok(own.max(unescorted_movement_cost(rules, game, peer, to)?));
    }
    Ok(own)
}

fn unescorted_movement_cost(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
) -> Result<i32, String> {
    let u = game.units.get(id).ok_or("unknown unit")?;
    if !game.board.neighbors(u.plot).contains(&to) {
        return Err("destination is not adjacent".into());
    }
    if !can_enter(rules, game, id, to) {
        return Err("destination is impassable, closed, or occupied".into());
    }
    let p = game.board.get(to).unwrap();
    let from = game.board.get(u.plot).unwrap();
    if is_water(p) != is_water(from)
        && let Some(cost) = crate::civilization::complete::embark_movement_cost(rules, game, id)
    {
        return Ok(cost);
    }
    if p.road > 0 && from.road > 0 && !p.pillaged && !from.pillaged {
        return Ok(1);
    }
    if !crate::tactics::ignores_zoc(game, id)
        && !matches!(
            rules.units[&u.kind].class,
            UnitClass::LightCavalry
                | UnitClass::HeavyCavalry
                | UnitClass::Civilian
                | UnitClass::Support
                | UnitClass::Religious
        )
        && zone_of_control(rules, game, u.owner, to)
    {
        return Ok(u.movement.max(1));
    }
    if crate::religion::movement_ignores_terrain(game, u) {
        return Ok(1);
    }
    if let Some(cost) = crate::civilization::complete::unique_terrain_cost(game, id, to) {
        return Ok(cost);
    }
    Ok(crate::tactics::terrain_movement_cost(
        game,
        id,
        to,
        if game.board.is_river_crossing(u.plot, to) {
            3
        } else {
            1
        } + i32::from(p.hills && !crate::geography::ignores_hills(game, id))
            + crate::geography::terrain_movement_cost(game, to)
            + i32::from(matches!(
                p.feature,
                Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
            )),
    ))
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
pub fn research_cost(rules: &Ruleset, player: &Player, key: &str, civic: bool) -> Option<i32> {
    let (map, boosted) = if civic {
        (&rules.civics, &player.boosted_civics)
    } else {
        (&rules.technologies, &player.boosted_techs)
    };
    map.get(key).map(|d| {
        if boosted.contains(key) {
            d.cost * (100 - civilization::research_boost_percent(rules, player, civic)) / 100
        } else {
            d.cost
        }
    })
}
pub fn can_research(rules: &Ruleset, player: &Player, key: &str, civic: bool) -> bool {
    let (map, known) = if civic {
        (&rules.civics, &player.civics)
    } else {
        (&rules.technologies, &player.technologies)
    };
    !known.contains(key)
        && map
            .get(key)
            .is_some_and(|d| d.prerequisites.iter().all(|k| known.contains(k)))
}
pub fn production_cost(rules: &Ruleset, p: &Production) -> Option<i32> {
    match p {
        Production::Unit(k) => rules.units.get(k).map(|d| d.cost),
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
        base + bonus + crate::ordinary_content::extra_district_adjacency(game, plot, family);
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
        let mut percent = crate::ordinary_content::district_adjacency_percent(game, owner, family);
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
        adjacency += crate::ordinary_content::adjacency_conversion(game, owner, family, adjacency);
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
    Purchase { faith: bool },
}

pub fn can_produce(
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

fn apply_percent(value: i32, percent: i32) -> i32 {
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
        capital: city.capital,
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
    if let Some(government) = rules.governments.get(&player.government) {
        result.extend(government.modifiers.iter());
    }
    for policy in &player.policies {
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
            if let Some(d) = game.districts.get(*id).filter(|d| !d.pillaged) {
                for key in &d.buildings {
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
    let cities = game
        .cities
        .iter()
        .filter(|(_, city)| city.owner == actor)
        .filter(|(_, city)| {
            city.districts
                .iter()
                .filter_map(|id| game.districts.get(*id))
                .any(|d| {
                    !d.pillaged
                        && ["commercial_hub", "harbor"].iter().any(|base| {
                            civilization::is_kind(rules, ContentKind::District, &d.kind, base)
                        })
                })
        })
        .count();
    (1 + bonus
        + crate::culture::trade_capacity_bonus(game, actor) as i64
        + crate::congress::trade_capacity_bonus(game, actor) as i64
        + crate::civilization::complete::trade_capacity_bonus(rules, game, actor) as i64
        + crate::ordinary_content::trade_capacity_bonus(game, actor) as i64
        + cities as i64)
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
        return crate::production_rules::adapter::unit_production_rate(
            rules, game, city, key, base,
        );
    }
    let mut context = city_context(game, c);
    match p {
        Production::Unit(k) => context.unit_class = rules.units.get(k).map(|u| class_key(u.class)),
        Production::District { kind, .. } => {
            context.district = Some(
                rules
                    .unique_content
                    .get(kind)
                    .and_then(|u| u.replaces.as_deref())
                    .unwrap_or(kind),
            )
        }
        _ => {}
    }
    let mut percent =
        crate::civilization::traits::contextual_production_percent(rules, game, city, p)
            + crate::congress::production_percent(rules, game, p)
            + civilization::production_percent(rules, player, p)
            + crate::diplomacy::production_percent(game, city, p)
            + crate::religion::production_bonus(rules, game, city, p)
            + crate::culture::production_percent(rules, game, city, p)
            + crate::ordinary_content::production_percent(rules, game, city, p)
            + match p {
                Production::Building(_) => crate::culture::corporation_city_bonus(
                    game,
                    city,
                    crate::culture::IndustryBonus::Buildings,
                ),
                Production::Unit(k) => rules.units.get(k).map_or(0, |d| {
                    crate::culture::corporation_city_bonus(
                        game,
                        city,
                        if matches!(
                            d.class,
                            UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
                        ) {
                            crate::culture::IndustryBonus::Civilian
                        } else {
                            crate::culture::IndustryBonus::Military
                        },
                    )
                }),
                _ => 0,
            }
            + crate::environment::production_percent(rules, game, c.owner, p)
            + crate::diplomacy::citystate_production_percent(game, city, p)
            + if matches!(p, Production::Unit(_)) {
                crate::diplomacy::alliance_unit_production_percent(game, c.owner)
            } else {
                0
            }
            + match p {
                Production::District { plot, .. } | Production::Wonder { plot, .. } => {
                    crate::geography::production_bonus(game, *plot)
                }
                _ => 0,
            };
    for m in modifiers(rules, game, c.owner, Some(c)) {
        if m.target == Target::City
            && matches!(
                m.condition,
                crate::modifier::Condition::UnitClass(_) | crate::modifier::Condition::District(_)
            )
            && m.condition.matches(&context)
            && let Effect::ProductionPercent(v) = m.effect
        {
            percent += v;
        }
    }
    apply_percent(base, percent)
}

/// Actual cost including world-state-dependent dedication bonuses.
pub fn research_cost_in_game(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    key: &str,
    civic: bool,
) -> Option<i32> {
    let p = game.players.get(owner)?;
    let (defs, boosted) = if civic {
        (&rules.civics, &p.boosted_civics)
    } else {
        (&rules.technologies, &p.boosted_techs)
    };
    defs.get(key).map(|d| {
        if boosted.contains(key) {
            let percent = (civilization::research_boost_percent(rules, p, civic)
                + crate::environment::research_boost_bonus(game, owner, civic))
            .clamp(0, 100);
            d.cost * (100 - percent) / 100
        } else {
            d.cost
        }
    })
}

/// Contextual production costs, including research-scaled districts.
pub fn production_cost_in_city(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
) -> Option<i32> {
    if let Production::Repair(target) = item {
        crate::tactics::repair_cost(rules, game, city, target)
    } else if matches!(item, Production::Building(k) if k == "flood_barrier") {
        game.cities.get(city)?;
        Some(crate::environment::flood_barrier_cost(game, city))
    } else if let Production::District { kind, .. } = item {
        crate::city_economy::district_cost(rules, game, city, kind)
    } else if let Production::Unit(key) = item {
        let owner = game.cities.get(city)?.owner;
        Some(apply_percent(
            production_cost(rules, item)?,
            crate::ordinary_content::unit_production_cost_percent(rules, game, owner, key),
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
    tile_yields(rules, game, plot)
        + crate::diplomacy::citystate_plot_yields(rules, game, city, plot)
        + crate::diplomacy::special_improvement_yields(rules, game, city, plot)
        + crate::culture::mausoleum_coast_yields(game, city, plot)
        + crate::ordinary_content::plot_yields(rules, game, city, plot)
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
    let discount = if matches!(item, Production::Unit(k) if rules.units.get(k).is_some_and(|d| d.domain == Domain::Land && !matches!(d.class, UnitClass::Civilian | UnitClass::Religious)))
    {
        crate::diplomacy::citystate_unit_purchase_discount(game, city)
    } else {
        0
    };
    let owner = game.cities.get(city).map(|c| c.owner);
    let ordinary = owner.map_or(0, |actor| {
        crate::ordinary_content::purchase_percent(rules, game, actor, item)
    });
    (base - discount + ordinary).max(0)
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
            "naturalist" => return Some(crate::culture::naturalist_cost(game, actor)),
            "rock_band" => return Some(crate::rock_bands::purchase_cost(game, actor)),
            _ => {}
        }
    }
    if faith
        && let Production::Unit(kind) = item
        && rules
            .units
            .get(kind)
            .is_some_and(|d| d.class == UnitClass::Religious || kind == "warrior_monk")
    {
        return crate::religion::purchase_cost(rules, game, city, kind);
    }
    let base = match item {
        Production::Unit(kind) => {
            let d = rules.units.get(kind)?;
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
            cost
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
            let currency = crate::diplomacy::district_purchase_currency(game, city)?;
            if !matches!(
                (currency, faith),
                (crate::diplomacy::GovernorPurchaseCurrency::Faith, true)
                    | (crate::diplomacy::GovernorPurchaseCurrency::Gold, false)
            ) {
                return None;
            }
            let cost = production_cost_in_city(rules, game, city, item)?.saturating_mul(if faith {
                2
            } else {
                4
            });
            cost.saturating_mul(crate::diplomacy::district_purchase_cost_percent(game, city)) / 100
        }
        _ => return None,
    };
    Some(
        (i64::from(base) * i64::from(purchase_percent(rules, game, city, item, faith)) / 100)
            .clamp(0, i64::from(i32::MAX)) as i32,
    )
}

/// One amenity per distinct available resource, allocated to the largest cities.
/// Capacity belongs to immutable resource definitions; copies remain tradable.
pub fn luxury_amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let Some(player) = game.players.get(c.owner) else {
        return 0;
    };
    let mut cities: Vec<_> = game
        .cities
        .iter()
        .filter(|(_, c2)| c2.owner == c.owner)
        .map(|(id, c2)| (std::cmp::Reverse(c2.population), id))
        .collect();
    cities.sort();
    let Some(rank) = cities.iter().position(|(_, id)| *id == city) else {
        return 0;
    };
    let mut resources: std::collections::BTreeMap<String, i32> = player
        .resources
        .iter()
        .filter(|(key, count)| {
            **count > 0
                && rules
                    .resources
                    .get(*key)
                    .is_some_and(|d| d.class == ResourceClass::Luxury)
        })
        .map(|(key, count)| (key.clone(), *count))
        .collect();
    for key in crate::diplomacy::amenity_resource_keys(rules, game, c.owner) {
        resources.entry(key).or_insert(1);
    }
    resources
        .iter()
        .filter(|(key, _)| {
            rules
                .resources
                .get(*key)
                .is_some_and(|d| rank < d.amenity_cities as usize)
        })
        .map(|(key, count)| 1 + crate::congress::luxury_amenity_delta(game, key, *count))
        .sum()
}
