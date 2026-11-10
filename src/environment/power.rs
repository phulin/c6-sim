use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerBreakdown {
    pub demand: u32,
    pub renewable: u32,
    pub fuel_power: u32,
    pub supplied: u32,
    pub powered_buildings: BTreeSet<String>,
    pub unpowered_buildings: BTreeSet<String>,
}

/// A serialized dispatch input identity prevents a purchased, pillaged or captured
/// building and changed fuel stock from inheriting a previous dispatch result.
pub(super) fn power_context(game: &Game, actor: PlayerId) -> String {
    let cities: Vec<_> = game
        .cities
        .iter()
        .filter(|(_, c)| c.owner == actor)
        .map(|(id, c)| (id, c.plot, &c.territory))
        .collect();
    let districts: Vec<_> = game
        .districts
        .iter()
        .filter(|(_, d)| game.cities.get(d.city).is_some_and(|c| c.owner == actor))
        .collect();
    let tiles: Vec<_> = cities
        .iter()
        .flat_map(|(_, _, territory)| territory.iter())
        .filter_map(|id| game.board.get(*id).map(|p| (*id, &p.improvement)))
        .collect();
    serde_json::to_string(&(
        game.players
            .get(actor)
            .map(|p| (&p.resources, &p.governors, &p.government)),
        game.players
            .iter()
            .map(|(id, p)| (id, &p.envoys))
            .collect::<Vec<_>>(),
        &game.world.wonders,
        cities,
        districts,
        tiles,
    ))
    .expect("serializable dispatch inputs")
}
pub fn preview_power(
    game: &Game,
    actor: PlayerId,
) -> (BTreeMap<CityId, Power>, BTreeMap<String, i32>) {
    dispatch_power(game, actor)
}
pub fn effective_power(game: &Game, city: CityId) -> Power {
    let Some(c) = game.cities.get(city) else {
        return Power::default();
    };
    if game.systems.environment.power_context.get(&c.owner) == Some(&power_context(game, c.owner)) {
        if let Some(power) = game.systems.environment.power.get(&city) {
            return power.clone();
        }
    }
    preview_power(game, c.owner)
        .0
        .remove(&city)
        .unwrap_or_default()
}
pub fn power_breakdown(game: &Game, city: CityId) -> PowerBreakdown {
    let Some(_) = game.cities.get(city) else {
        return PowerBreakdown::default();
    };
    let power = effective_power(game, city);
    let renewable = renewable_power(game, city).min(power.supplied);
    let mut result = PowerBreakdown {
        demand: power.demand,
        supplied: power.supplied,
        renewable,
        fuel_power: power.supplied - renewable,
        ..Default::default()
    };
    let mut left = power.supplied;
    for b in buildings(game, city) {
        let need = power_building(b).0;
        if need == 0 {
            continue;
        }
        if left >= need {
            left -= need;
            result.powered_buildings.insert(b.into());
        } else {
            result.unpowered_buildings.insert(b.into());
        }
    }
    result
}
pub fn regional_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let stacks = crate::diplomacy::regional_industrial_stacks(game, city);
    let radius = 6 + crate::diplomacy::citystate_regional_range(game, c.owner);
    let mut factories = Vec::new();
    let mut plants = Vec::new();
    let mut plant_science = 0;
    for (_, d) in game.districts.iter().filter(|(_, d)| {
        !d.pillaged
            && game
                .cities
                .get(d.city)
                .is_some_and(|source| source.owner == c.owner)
            && game
                .board
                .distance(d.plot, c.plot)
                .is_some_and(|n| n <= radius)
    }) {
        for factory in ["factory", "electronics_factory"] {
            if d.buildings.contains(factory) {
                let supplied = power_breakdown(game, d.city)
                    .powered_buildings
                    .contains(factory);
                let england = game
                    .players
                    .get(c.owner)
                    .is_some_and(|p| p.civilization == "england");
                let value = 300
                    + if supplied && england { 400 } else { 0 }
                    + if supplied {
                        if factory == "electronics_factory" {
                            500
                        } else {
                            300
                        }
                    } else {
                        0
                    };
                factories.push((d.city, value));
            }
        }
        if d.buildings.contains("oil_power_plant") {
            plants.push((d.city, 300));
        }
        if d.buildings.contains("nuclear_power_plant") {
            plants.push((d.city, 400));
            plant_science = plant_science.max(300);
        }
    }
    let own_factory = factories
        .iter()
        .filter(|(id, _)| *id == city)
        .map(|(_, v)| *v)
        .sum::<i32>();
    let own_plant = buildings(game, city)
        .filter(|b| matches!(*b, "oil_power_plant" | "nuclear_power_plant"))
        .filter_map(|b| rules.buildings.get(b))
        .map(|b| b.yields)
        .fold(Yields::ZERO, |mut a, b| {
            a.production = a.production.max(b.production);
            a.science = a.science.max(b.science);
            a
        });
    let own_coal = game
        .districts
        .iter()
        .filter(|(_, d)| d.city == city && !d.pillaged && d.buildings.contains("coal_power_plant"))
        .map(|(_, d)| crate::query::district_adjacency(rules, game, d.plot, &d.kind).production)
        .sum::<i32>();
    let factory = if stacks {
        factories.iter().map(|(_, v)| *v).sum::<i32>()
    } else {
        factories.iter().map(|(_, v)| *v).max().unwrap_or(0)
    };
    let plant = if stacks {
        plants.iter().map(|(_, v)| *v).sum::<i32>()
    } else {
        plants.iter().map(|(_, v)| *v).max().unwrap_or(0)
    };
    Yields {
        production: (factory - own_factory).max(0)
            + (plant - own_plant.production - own_coal).max(0),
        science: (plant_science - own_plant.science).max(0),
        ..Yields::ZERO
    }
}
pub fn reactor_age(game: &Game, city: CityId) -> Option<u32> {
    game.districts
        .iter()
        .filter(|(_, d)| d.city == city && d.buildings.contains("nuclear_power_plant"))
        .map(|(id, _)| {
            game.systems
                .environment
                .reactor_age
                .get(&id)
                .copied()
                .unwrap_or(0)
        })
        .max()
}
/// Completion hook for an externally selected, production-funded project.
pub fn project_completed(game: &mut Game, actor: PlayerId, city: CityId, project: &str) {
    if !game.cities.get(city).is_some_and(|c| c.owner == actor) {
        return;
    }
    if project == "recommission_nuclear_reactor" {
        let ids: Vec<_> = game
            .districts
            .iter()
            .filter(|(_, d)| d.city == city && d.buildings.contains("nuclear_power_plant"))
            .map(|(id, _)| id)
            .collect();
        for id in ids {
            game.systems.environment.reactor_age.insert(id, 0);
        }
    }
    if project == "carbon_recapture" {
        let amount = 50_000;
        *game.systems.environment.emissions.entry(actor).or_default() -= amount;
        game.world.co2 = game.world.co2.saturating_sub(amount).max(0);
        if let Some(p) = game.players.get_mut(actor) {
            p.diplomatic_favor += 30;
        }
    }
    let target = match project {
        "convert_to_coal_power" => Some("coal_power_plant"),
        "convert_to_oil_power" => Some("oil_power_plant"),
        "convert_to_nuclear_power" => Some("nuclear_power_plant"),
        _ => None,
    };
    if let Some(target) = target {
        for (id, d) in game.districts.iter_mut().filter(|(_, d)| {
            d.city == city
                && d.buildings.iter().any(|key| {
                    matches!(
                        key.as_str(),
                        "coal_power_plant" | "oil_power_plant" | "nuclear_power_plant"
                    )
                })
        }) {
            for k in ["coal_power_plant", "oil_power_plant", "nuclear_power_plant"] {
                d.buildings.remove(k);
            }
            d.buildings.insert(target.into());
            game.systems.environment.reactor_age.insert(id, 0);
        }
        game.systems.environment.power_context.remove(&actor);
    }
}
pub fn project_allowed(game: &Game, city: CityId, key: &str) -> bool {
    match key {
        "recommission_nuclear_reactor" => reactor_age(game, city).is_some(),
        "convert_to_coal_power" | "convert_to_oil_power" | "convert_to_nuclear_power" => {
            let target = match key {
                "convert_to_coal_power" => "coal_power_plant",
                "convert_to_oil_power" => "oil_power_plant",
                _ => "nuclear_power_plant",
            };
            !buildings(game, city).any(|b| b == target)
                && buildings(game, city).any(|b| {
                    matches!(
                        b,
                        "coal_power_plant" | "oil_power_plant" | "nuclear_power_plant"
                    )
                })
        }

        _ => true,
    }
}
pub(super) fn advance_reactors(game: &mut Game, actor: PlayerId) {
    let plants: Vec<_> = game
        .districts
        .iter()
        .filter(|(_, d)| {
            !d.pillaged
                && d.buildings.contains("nuclear_power_plant")
                && game.cities.get(d.city).is_some_and(|c| c.owner == actor)
        })
        .map(|(id, d)| (id, d.plot))
        .collect();
    for (id, plot) in plants {
        let age = game.systems.environment.reactor_age.entry(id).or_default();
        *age = age.saturating_add(1);
        // Explicit simulator risk bands, not an assertion about native odds.
        let risk = match *age {
            0..=9 => 0,
            10..=19 => 1,
            20..=29 => 2,
            _ => 3,
        };
        if risk > 0 && game.rng.gameplay.below(100).unwrap() < risk {
            resolve_disaster(game, DisasterKind::NuclearAccident, plot, risk);
        }
    }
}
/// Consumption emissions shared with rail construction and resource upkeep hooks.
/// Public raw carbon units per resource for a power plant (unit upkeep uses half).
pub fn record_resource_burn(game: &mut Game, actor: PlayerId, resource: &str, amount: i32) {
    if amount <= 0 {
        return;
    }
    let weight = match resource {
        "coal" => 3280,
        "oil" => 1960,
        "uranium" => 768,
        _ => 0,
    };
    let emissions = amount.saturating_mul(weight);
    *game.systems.environment.emissions.entry(actor).or_default() += emissions;
    game.world.co2 = game.world.co2.saturating_add(emissions);
}

/// Unit resource upkeep emits half the carbon of generating power from that fuel.
pub fn record_unit_resource_burn(game: &mut Game, actor: PlayerId, resource: &str, amount: i32) {
    if amount <= 0 {
        return;
    }
    let weight = match resource {
        "coal" => 1640,
        "oil" => 980,
        "uranium" => 384,
        _ => 0,
    };
    let emissions = amount.saturating_mul(weight);
    *game.systems.environment.emissions.entry(actor).or_default() += emissions;
    game.world.co2 = game.world.co2.saturating_add(emissions);
}

pub fn coastal_lowland_count(game: &Game, city: CityId) -> u32 {
    game.cities.get(city).map_or(0, |c| {
        c.territory
            .iter()
            .filter(|id| {
                game.systems
                    .environment
                    .hazards
                    .get(id)
                    .is_some_and(|h| h.lowland.is_some() && !h.submerged)
            })
            .count() as u32
    })
}
/// Raw production cents, before ordinary production cost modifiers.
pub fn flood_barrier_cost(game: &Game, city: CityId) -> i32 {
    let phase = game.systems.environment.climate_phase;
    let half_meters = if phase == 0 { 0 } else { i32::from(phase) };
    8000i32
        .saturating_mul(coastal_lowland_count(game, city) as i32)
        .saturating_mul(2 + half_meters)
        / 2
}
pub fn flood_barrier_maintenance_adjustment(game: &Game, city: CityId) -> i32 {
    if !buildings(game, city).any(|b| b == "flood_barrier") {
        return 0;
    }
    let phase = game.systems.environment.climate_phase;
    let half_meters = if phase == 0 { 0 } else { i32::from(phase) };
    100 * (coastal_lowland_count(game, city) as i32) * (2 + half_meters) / 2 - 100
}

pub fn renewable_power(game: &Game, city: CityId) -> u32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let improvements = c
        .territory
        .iter()
        .filter_map(|id| game.board.get(*id))
        .filter_map(|p| p.improvement.as_ref())
        .filter(|i| !i.pillaged)
        .map(|i| match i.kind.as_str() {
            "solar_farm" | "wind_farm" | "offshore_wind_farm" => 2,
            "geothermal_plant" => 4,
            _ => 0,
        })
        .sum::<u32>();
    let hydro = game
        .districts
        .iter()
        .filter(|(_, d)| d.city == city && !d.pillaged && d.buildings.contains("hydroelectric_dam"))
        .count() as u32
        * 6;
    let biosphere = game
        .world
        .wonders
        .get("biosphere")
        .and_then(|id| game.cities.get(*id))
        .is_some_and(|city| city.owner == c.owner);
    (improvements + hydro + crate::diplomacy::renewable_extra_power(game, city))
        * if biosphere { 3 } else { 1 }
        + crate::diplomacy::citystate_power(game, city)
        + if game
            .players
            .get(c.owner)
            .is_some_and(|p| p.government == "synthetic_technocracy")
        {
            3
        } else {
            0
        }
}
