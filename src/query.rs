//! Derived gameplay values. All queries are pure and consume no RNG.
use crate::modifier::{Context, Effect, Modifier, Target};
use crate::{ids::*, model::*, rules::*, yields::Yields};

pub fn is_water(plot: &Plot) -> bool {
    matches!(plot.terrain, Terrain::Coast | Terrain::Ocean)
}
pub fn is_passable_land(plot: &Plot) -> bool {
    !is_water(plot) && plot.terrain != Terrain::Mountain
}

pub fn workable_plots(game: &Game, city: CityId) -> Vec<PlotId> {
    let Some(city) = game.cities.get(city) else {
        return Vec::new();
    };
    city.territory
        .iter()
        .copied()
        .filter(|p| {
            game.board.distance(city.plot, *p).is_some_and(|d| d <= 3)
                && game.board.get(*p).is_some_and(|p| {
                    p.owner == Some(city.owner)
                        && p.terrain != Terrain::Mountain
                        && p.district.is_none()
                        && p.wonder.is_none()
                })
        })
        .collect()
}
pub fn housing(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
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
    let mut total = if plot.river {
        5
    } else if coastal {
        3
    } else {
        2
    };
    total += city.housing_bonus;
    for p in &city.territory {
        if let Some(plot) = game.board.get(*p)
            && let Some(i) = &plot.improvement
            && !i.pillaged
        {
            total += rules.improvements.get(&i.kind).map_or(0, |d| d.housing);
        }
    }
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
}
pub fn amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(city) = game.cities.get(city) else {
        return 0;
    };
    let Some(player) = game.players.get(city.owner) else {
        return 0;
    };
    let mut total = city.amenities_bonus;
    // Compact model: each connected luxury supplies one amenity to each of up to four cities.
    if player
        .cities
        .iter()
        .take(4)
        .any(|id| game.cities.get(*id).is_some_and(|c| c.plot == city.plot))
    {
        total += player
            .resources
            .iter()
            .filter(|(k, n)| {
                **n > 0
                    && rules
                        .resources
                        .get(*k)
                        .is_some_and(|r| r.class == ResourceClass::Luxury)
            })
            .count() as i32;
    }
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
    total - (city.population.saturating_sub(2) / 2) as i32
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
            .is_some_and(|p| p.kind == PlayerKind::Barbarian)
            || game
                .players
                .get(b)
                .is_some_and(|p| p.kind == PlayerKind::Barbarian)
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
    if p.terrain == Terrain::Mountain {
        return y;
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
        && !p.pillaged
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
    y
}
pub fn city_yields(rules: &Ruleset, game: &Game, id: CityId) -> Yields {
    let Some(c) = game.cities.get(id) else {
        return Yields::ZERO;
    };
    let mut y = tile_yields(rules, game, c.plot);
    let workable = workable_plots(game, id);
    let mut worked: Vec<_> = c
        .worked_plots
        .iter()
        .copied()
        .filter(|p| *p != c.plot && workable.contains(p))
        .collect();
    // When no explicit assignments exist choose deterministic food/production-priority citizens.
    if worked.is_empty() {
        let mut candidates: Vec<_> = workable.into_iter().filter(|p| *p != c.plot).collect();
        candidates.sort_by_key(|p| {
            let v = tile_yields(rules, game, *p);
            (
                std::cmp::Reverse(
                    v.food * 2 + v.production * 2 + v.gold + v.science + v.culture + v.faith,
                ),
                *p,
            )
        });
        worked = candidates;
    }
    for p in worked.into_iter().take(c.population as usize) {
        y += tile_yields(rules, game, p);
    }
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
                    y += def.yields;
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
        if route.origin == id && route.remaining_turns > 0 {
            y += route.yields;
        }
    }
    let context = city_context(game, c);
    let mut percent = Yields::ZERO;
    for m in modifiers(rules, game, c.owner, Some(c)) {
        if m.target == Target::City && m.condition.matches(&context) {
            match m.effect {
                Effect::FlatYields(v) => y += v,
                Effect::YieldPercent(v) => percent += v,
                Effect::ProductionPercent(v) => percent.production += v,
                _ => {}
            }
        }
    }
    y.food = apply_percent(y.food, percent.food);
    y.production = apply_percent(y.production, percent.production);
    y.gold = apply_percent(y.gold, percent.gold);
    y.science = apply_percent(y.science, percent.science);
    y.culture = apply_percent(y.culture, percent.culture);
    y.faith = apply_percent(y.faith, percent.faith);
    y
}
#[derive(Clone, Debug)]
pub struct UnitStats {
    pub melee: i32,
    pub ranged: i32,
    pub bombard: i32,
    pub movement: i32,
    pub range: u32,
    pub sight: u32,
}
pub fn unit_stats(rules: &Ruleset, game: &Game, id: UnitId) -> Option<UnitStats> {
    let unit = game.units.get(id)?;
    let d = rules.units.get(&unit.kind)?;
    let wounded = (100 - unit.hp).max(0) / 10;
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
    let mut strength = 0;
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
    Some(UnitStats {
        melee: if d.melee > 0 {
            (d.melee - wounded + strength).max(0)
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
        range: d.range,
        sight: d.sight,
    })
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
    if p.terrain == Terrain::Mountain
        || p.city
            .and_then(|id| game.cities.get(id))
            .is_some_and(|c| c.owner != u.owner)
    {
        return false;
    }
    let Some(player) = game.players.get(u.owner) else {
        return false;
    };
    match d.domain {
        Domain::Sea if !is_water(p) && p.city.is_none() => return false,
        Domain::Land if is_water(p) => {
            if !player.technologies.contains("shipbuilding") {
                return false;
            }
            if p.terrain == Terrain::Ocean && !player.technologies.contains("cartography") {
                return false;
            }
        }
        _ => {}
    }
    if p.owner.is_some_and(|owner| {
        owner != u.owner
            && !at_war(game, u.owner, owner)
            && !game
                .diplomacy
                .relation(u.owner, owner)
                .is_some_and(|r| r.open_borders || r.alliance)
    }) {
        return false;
    }
    let civilian = matches!(
        d.class,
        UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
    );
    !game.units.iter().any(|(other, v)| {
        other != id
            && v.plot == to
            && (v.owner != u.owner
                || rules.units.get(&v.kind).is_some_and(|d| {
                    matches!(
                        d.class,
                        UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
                    ) == civilian
                }))
    })
}
pub fn movement_cost(rules: &Ruleset, game: &Game, id: UnitId, to: PlotId) -> Result<i32, String> {
    let u = game.units.get(id).ok_or("unknown unit")?;
    if !game.board.neighbors(u.plot).contains(&to) {
        return Err("destination is not adjacent".into());
    }
    if !can_enter(rules, game, id, to) {
        return Err("destination is impassable, closed, or occupied".into());
    }
    let p = game.board.get(to).unwrap();
    let from = game.board.get(u.plot).unwrap();
    if p.road > 0 && from.road > 0 {
        return Ok(1);
    }
    if zone_of_control(rules, game, u.owner, to) {
        return Ok(u.movement.max(1));
    }
    Ok(1 + i32::from(p.hills)
        + i32::from(matches!(
            p.feature,
            Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
        )))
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
            d.cost * 60 / 100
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
        Production::Project(k) => rules.projects.get(k).map(|d| d.cost),
    }
}
pub fn district_adjacency(rules: &Ruleset, game: &Game, plot: PlotId, kind: &str) -> Yields {
    let Some(def) = rules.districts.get(kind) else {
        return Yields::ZERO;
    };
    let mut amount = 0;
    for n in game.board.neighbors(plot) {
        let p = game.board.get(n).unwrap();
        amount += match kind {
            "campus" | "holy_site" => {
                if p.terrain == Terrain::Mountain {
                    100
                } else if matches!(p.feature, Some(Feature::Rainforest | Feature::Woods)) {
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
    def.adjacency.scale_percent(amount)
}
pub fn can_place_district(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    plot: PlotId,
    kind: &str,
) -> Result<(), String> {
    let c = game.cities.get(city).ok_or("unknown city")?;
    let def = rules.districts.get(kind).ok_or("unknown district")?;
    let p = game.board.get(plot).ok_or("unknown plot")?;
    let owner = game.players.get(c.owner).ok_or("unknown owner")?;
    if !requirements_met(owner, &def.requirements) {
        return Err("district prerequisites unmet".into());
    }
    if kind == "city_center"
        || !c.territory.contains(&plot)
        || p.owner != Some(c.owner)
        || p.city.is_some()
        || p.district.is_some()
        || p.wonder.is_some()
        || p.terrain == Terrain::Mountain
        || game.board.distance(c.plot, plot).is_none_or(|d| d > 3)
    {
        return Err("invalid district plot".into());
    }
    if def.coastal != is_water(p) {
        return Err("district land/coast placement mismatch".into());
    }
    if c.districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .any(|d| d.kind == kind)
    {
        return Err("district already present".into());
    }
    if def.specialty {
        let count = c
            .districts
            .iter()
            .filter_map(|id| game.districts.get(*id))
            .filter(|d| rules.districts.get(&d.kind).is_some_and(|d| d.specialty))
            .count();
        if count >= (1 + (c.population.saturating_sub(1) / 3)) as usize {
            return Err("specialty district population limit".into());
        }
    }
    if c.population < def.population_required {
        return Err("district population requirement unmet".into());
    }
    Ok(())
}
pub fn can_produce(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    p: &Production,
) -> Result<(), String> {
    let c = game.cities.get(city).ok_or("unknown city")?;
    let player = game.players.get(c.owner).ok_or("unknown owner")?;
    let requirements = match p {
        Production::Unit(k) => {
            let d = rules.units.get(k).ok_or("unknown unit")?;
            if d.can_found && c.population < 2 {
                return Err("settler requires population two".into());
            }
            if d.domain == Domain::Sea
                && !game
                    .board
                    .neighbors(c.plot)
                    .iter()
                    .any(|p| is_water(game.board.get(*p).unwrap()))
            {
                return Err("naval unit requires coastal city".into());
            }
            &d.requirements
        }
        Production::Building(k) => {
            let d = rules.buildings.get(k).ok_or("unknown building")?;
            let district = c
                .districts
                .iter()
                .filter_map(|id| game.districts.get(*id))
                .find(|v| v.kind == d.district && !v.pillaged)
                .ok_or("building district missing")?;
            if district.buildings.contains(k) {
                return Err("building already present".into());
            }
            if d.prerequisite_building
                .as_ref()
                .is_some_and(|k| !district.buildings.contains(k))
            {
                return Err("prerequisite building missing".into());
            }
            &d.requirements
        }
        Production::District { kind, plot } => {
            can_place_district(rules, game, city, *plot, kind)?;
            &rules.districts[kind].requirements
        }
        Production::Wonder { kind, plot } => {
            let d = rules.wonders.get(kind).ok_or("unknown wonder")?;
            let p = game.board.get(*plot).ok_or("unknown plot")?;
            if game.world.wonders.contains_key(kind)
                || !c.territory.contains(plot)
                || p.owner != Some(c.owner)
                || p.city.is_some()
                || p.district.is_some()
                || p.wonder.is_some()
                || p.terrain == Terrain::Mountain
                || d.required_terrain.is_some_and(|t| t != p.terrain)
                || d.required_feature.is_some_and(|f| p.feature != Some(f))
                || d.coastal
                    && !game
                        .board
                        .neighbors(*plot)
                        .iter()
                        .any(|p| is_water(game.board.get(*p).unwrap()))
            {
                return Err("invalid wonder placement".into());
            }
            &d.requirements
        }
        Production::Project(k) => {
            let d = rules.projects.get(k).ok_or("unknown project")?;
            if d.district.as_ref().is_some_and(|k| {
                !c.districts
                    .iter()
                    .filter_map(|id| game.districts.get(*id))
                    .any(|d| &d.kind == k && !d.pillaged)
            }) {
                return Err("project district missing".into());
            }
            if d.science_victory_step
                .is_some_and(|s| s != player.science_victory_steps + 1)
            {
                return Err("space project sequence unmet".into());
            }
            &d.requirements
        }
    };
    if requirements_met(player, requirements) {
        Ok(())
    } else {
        Err("production prerequisites unmet".into())
    }
}

fn apply_percent(value: i32, percent: i32) -> i32 {
    (i64::from(value) * (100 + i64::from(percent)) / 100)
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}
fn city_context<'a>(game: &'a Game, city: &City) -> Context<'a> {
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
fn modifiers<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    city: Option<&'a City>,
) -> Vec<&'a Modifier> {
    let Some(player) = game.players.get(owner) else {
        return Vec::new();
    };
    let mut result: Vec<_> = player.modifiers.iter().collect();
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
fn class_key(class: UnitClass) -> &'static str {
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
        UnitClass::AirFighter => "air_fighter",
        UnitClass::AirBomber => "air_bomber",
        UnitClass::Civilian => "civilian",
        UnitClass::Religious => "religious",
        UnitClass::Support => "support",
    }
}

/// Find the first unoccupied deployment slot in deterministic city/neighbor order.
pub fn deployment_plot(rules: &Ruleset, game: &Game, city: CityId, key: &str) -> Option<PlotId> {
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
                .any(|d| !d.pillaged && matches!(d.kind.as_str(), "commercial_hub" | "harbor"))
        })
        .count();
    (1 + bonus + cities as i64).max(0) as usize
}
