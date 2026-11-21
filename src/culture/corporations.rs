//! Optional Monopolies and Corporations economy, reconstructed from public rules.
use super::*;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CorporationState {
    pub enabled: bool,
    pub products_created: BTreeMap<String, u32>,
    pub pending_products: BTreeMap<CityId, u32>,
    pub product_resources: BTreeMap<u32, String>,
}
fn tile_city(game: &Game, plot: PlotId) -> Option<CityId> {
    game.cities
        .iter()
        .find(|(_, c)| c.territory.contains(&plot))
        .map(|(id, _)| id)
}
fn resource(game: &Game, plot: PlotId) -> Option<&str> {
    game.board.get(plot)?.resource.as_deref()
}
fn controls_connected_deposit(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    owner: PlayerId,
    plot: PlotId,
) -> bool {
    (owner == actor || crate::diplomacy::suzerain(game, owner) == Some(actor))
        && crate::resources::connected_deposit(rules, game, plot).is_some()
}
fn control_count(rules: &Ruleset, game: &Game, actor: PlayerId, key: &str) -> usize {
    game.board
        .plots
        .iter()
        .enumerate()
        .filter(|&(index, tile)| {
            tile.resource.as_deref() == Some(key)
                && tile.owner.is_some_and(|owner| {
                    controls_connected_deposit(rules, game, actor, owner, PlotId(index as u32))
                })
        })
        .count()
}
pub(super) fn controlled_luxury_sources(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<_, _> = rules
        .resources
        .iter()
        .filter(|(_, def)| def.class == ResourceClass::Luxury)
        .map(|(key, _)| (key.clone(), 0))
        .collect();
    if counts.is_empty() {
        return counts;
    }
    for (index, tile) in game.board.plots.iter().enumerate() {
        if let Some(owner) = tile.owner
            && let Some(count) = tile.resource.as_deref().and_then(|key| counts.get_mut(key))
            && controls_connected_deposit(rules, game, actor, owner, PlotId(index as u32))
        {
            *count += 1;
        }
    }
    counts
}
fn city_has(game: &Game, city: CityId, kind: &str) -> bool {
    game.cities.get(city).is_some_and(|c| {
        c.territory.iter().any(|p| {
            game.board
                .get(*p)
                .and_then(|t| t.improvement.as_ref())
                .is_some_and(|i| i.kind == kind)
        })
    })
}
pub(super) fn industry_site(rules: &Ruleset, tile: &Plot) -> bool {
    tile.city.is_none()
        && tile.district.is_none()
        && tile.wonder.is_none()
        && tile.improvement.is_some()
        && crate::resources::connected_tile_deposit(rules, tile).is_some()
}
pub fn can_build_industry(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
) -> bool {
    let Some(tile) = game.board.get(plot) else {
        return false;
    };
    let Some(key) = tile.resource.as_deref() else {
        return false;
    };
    let Some(city) = tile_city(game, plot) else {
        return false;
    };
    game.systems.culture.corporations.enabled
        && game
            .players
            .get(actor)
            .is_some_and(|p| p.technologies.contains("currency") && p.visible.contains(&plot))
        && owned(game, actor, city)
        && tile.owner == Some(actor)
        && industry_site(rules, tile)
        && !crate::environment::flood_at(game, plot)
        && crate::resources::resource_revealed(rules, game, actor, key)
        && crate::engine::workers::unrestricted(game, plot)
        && !crate::tactics::unit_pending(game, unit)
        && game.units.get(unit).is_some_and(|u| {
            u.owner == actor
                && u.plot == plot
                && u.kind == "builder"
                && !u.movement.is_empty()
                && u.charges > 0
        })
        && rules
            .resources
            .get(key)
            .is_some_and(|r| r.class == ResourceClass::Luxury)
        && control_count(rules, game, actor, key) >= 2
        && !city_has(game, city, "industry")
        && !city_has(game, city, "corporation")
        && !game.board.plots.iter().any(|t| {
            t.owner == Some(actor)
                && t.resource.as_deref() == Some(key)
                && t.improvement
                    .as_ref()
                    .is_some_and(|i| i.kind == "industry" || i.kind == "corporation")
        })
}
pub fn can_create_corporation(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    person: u32,
    plot: PlotId,
) -> bool {
    let Some(key) = resource(game, plot) else {
        return false;
    };
    let Some(city) = tile_city(game, plot) else {
        return false;
    };
    let map_count = game
        .board
        .plots
        .iter()
        .filter(|t| t.resource.as_deref() == Some(key))
        .count();
    game.systems.culture.corporations.enabled
        && game
            .players
            .get(actor)
            .is_some_and(|p| p.technologies.contains("economics"))
        && owned(game, actor, city)
        && game
            .systems
            .culture
            .people
            .get(person as usize)
            .is_some_and(|p| {
                p.owner == actor
                    && p.charges > 0
                    && p.activations == 0
                    && p.on_map()
                        .is_some_and(|(current, movement)| current == plot && !movement.is_empty())
                    && roster()
                        .iter()
                        .any(|d| d.id == p.definition && d.class == Class::Merchant)
            })
        && game
            .board
            .get(plot)
            .and_then(|t| t.improvement.as_ref())
            .is_some_and(|i| i.kind == "industry" && !i.pillaged)
        && control_count(rules, game, actor, key) >= map_count.min(3)
        && !city_has(game, city, "corporation")
        && !game.board.plots.iter().any(|t| {
            t.resource.as_deref() == Some(key)
                && t.improvement
                    .as_ref()
                    .is_some_and(|i| i.kind == "corporation")
        })
}
pub fn build_industry(
    rules: &Ruleset,
    game: &mut Game,
    _actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
) {
    game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "industry".into(),
        pillaged: false,
    });
    consume_unit(rules, game, unit);
}
pub fn create_corporation(rules: &Ruleset, game: &mut Game, person: u32, plot: PlotId) {
    let actor = game.systems.culture.people[person as usize].owner;
    game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "corporation".into(),
        pillaged: false,
    });
    people::retire_person(rules, game, person as usize);
    people::on_person_expenditure(rules, game, actor, plot);
}
pub fn corporation_resource(game: &Game, city: CityId) -> Option<&str> {
    let c = game.cities.get(city)?;
    c.territory.iter().find_map(|p| {
        let t = game.board.get(*p)?;
        t.improvement
            .as_ref()
            .filter(|i| i.kind == "corporation" && !i.pillaged)?;
        t.resource.as_deref()
    })
}
pub fn product_project_available(game: &Game, city: CityId) -> bool {
    game.systems.culture.corporations.enabled
        && corporation_resource(game, city).is_some_and(|key| {
            game.systems
                .culture
                .corporations
                .products_created
                .get(key)
                .copied()
                .unwrap_or(0)
                + game
                    .systems
                    .culture
                    .corporations
                    .pending_products
                    .get(&city)
                    .copied()
                    .unwrap_or(0)
                < 5
        })
}
/// Production completion reserves a product; its placement remains an external decision.
pub fn product_project_completed(game: &mut Game, city: CityId) {
    *game
        .systems
        .culture
        .corporations
        .pending_products
        .entry(city)
        .or_default() += 1;
}
pub fn can_place_product(game: &Game, actor: PlayerId, city: CityId, to: &Slot) -> bool {
    game.systems.culture.corporations.enabled
        && owned(game, actor, city)
        && game
            .systems
            .culture
            .corporations
            .pending_products
            .get(&city)
            .copied()
            .unwrap_or(0)
            > 0
        && corporation_resource(game, city).is_some()
        && slot_valid(game, actor, to, WorkKind::Product)
        && free(game, to)
}
pub fn place_product(game: &mut Game, actor: PlayerId, city: CityId, to: Slot) {
    let key = corporation_resource(game, city).unwrap().to_owned();
    let number = game
        .systems
        .culture
        .corporations
        .products_created
        .get(&key)
        .copied()
        .unwrap_or(0)
        + 1;
    let id = game.systems.culture.works.len() as u32;
    game.systems
        .culture
        .corporations
        .product_resources
        .insert(id, key.clone());
    game.systems
        .culture
        .corporations
        .products_created
        .insert(key.clone(), number);
    *game
        .systems
        .culture
        .corporations
        .pending_products
        .get_mut(&city)
        .unwrap() -= 1;
    game.systems.culture.works.push(Work {
        name: format!("{key} product {number}"),
        creator: format!("corporation:{key}"),
        kind: WorkKind::Product,
        era: game.world.era,
        origin: actor,
        location: to.into(),
    });
}
pub fn corporation_tile_yields(game: &Game, plot: PlotId) -> Yields {
    if !game.systems.culture.corporations.enabled {
        return Yields::ZERO;
    }
    match game
        .board
        .get(plot)
        .and_then(|t| t.improvement.as_ref())
        .filter(|i| !i.pillaged)
        .map(|i| i.kind.as_str())
    {
        Some("industry") => Yields {
            food: 200,
            production: 200,
            gold: 100,
            ..Yields::ZERO
        },
        Some("corporation") => Yields {
            food: 400,
            production: 1000,
            gold: 300,
            ..Yields::ZERO
        },
        _ => Yields::ZERO,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum IndustryBonus {
    Faith,
    Growth,
    Culture,
    Gold,
    Buildings,
    Science,
}
fn industry_bonus(key: &str) -> Option<(IndustryBonus, i32)> {
    match key {
        "amber" | "dyes" | "incense" | "pearls" => Some((IndustryBonus::Faith, 25)),
        "cocoa" | "honey" | "salt" | "sugar" => Some((IndustryBonus::Growth, 20)),
        "coffee" | "silk" | "spices" | "wine" => Some((IndustryBonus::Culture, 20)),
        "diamonds" | "jade" | "silver" | "truffles" => Some((IndustryBonus::Gold, 25)),
        "gypsum" | "marble" => Some((IndustryBonus::Buildings, 30)),
        "mercury" | "tea" | "turtles" => Some((IndustryBonus::Science, 15)),
        _ => None,
    }
}
pub fn corporation_city_bonus(game: &Game, city: CityId, key: IndustryBonus) -> i32 {
    if !game.systems.culture.corporations.enabled {
        return 0;
    }
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let mut bonus = 0;
    for p in &c.territory {
        let Some(t) = game.board.get(*p) else {
            continue;
        };
        let Some(i) = t.improvement.as_ref().filter(|i| !i.pillaged) else {
            continue;
        };
        let Some(resource) = t.resource.as_deref() else {
            continue;
        };
        let Some((kind, n)) = industry_bonus(resource) else {
            continue;
        };
        if kind == key {
            bonus += n * match i.kind.as_str() {
                "industry" => 1,
                "corporation" => 2,
                _ => 0,
            };
        }
    }
    for (id, w) in game
        .systems
        .culture
        .works
        .iter()
        .enumerate()
        .filter(|(id, w)| {
            w.location.city() == Some(city) && !game.systems.culture.destroyed_works.contains(&(*id as u32))
        })
    {
        if w.kind == WorkKind::Product
            && let Some(r) = game
                .systems
                .culture
                .corporations
                .product_resources
                .get(&(id as u32))
        {
            let Some((kind, n)) = industry_bonus(r) else {
                continue;
            };
            if kind == key {
                bonus += n;
            }
        }
    }
    bonus
}
pub(crate) fn corporation_housing_sources(
    evaluation: &mut crate::query::housing::HousingEvaluator<'_, '_>,
) {
    use crate::query::housing::{HousingEffect, HousingSource};
    evaluation.add(
        HousingSource::CorporationGrowth,
        HousingEffect::GrowthIndustryPercent(corporation_city_bonus(
            evaluation.game,
            evaluation.city_id,
            IndustryBonus::Growth,
        )),
    );
}
pub fn corporation_housing(game: &Game, city: CityId) -> i32 {
    crate::query::housing::corporation_growth_housing(corporation_city_bonus(
        game,
        city,
        IndustryBonus::Growth,
    ))
}
pub fn product_yields(game: &Game, work: u32) -> Yields {
    let Some(key) = game
        .systems
        .culture
        .corporations
        .product_resources
        .get(&work)
    else {
        return Yields::ZERO;
    };
    match key.as_str() {
        "amber" | "coffee" | "jade" | "marble" | "silk" => Yields {
            culture: 300,
            ..Yields::ZERO
        },
        "citrus" | "furs" | "honey" | "salt" | "spices" | "sugar" | "wine" => Yields {
            food: 300,
            ..Yields::ZERO
        },
        "cocoa" | "cotton" | "diamonds" | "silver" | "truffles" => Yields {
            gold: 600,
            ..Yields::ZERO
        },
        "dyes" | "incense" | "pearls" | "tobacco" => Yields {
            faith: 400,
            ..Yields::ZERO
        },
        "gypsum" | "ivory" | "olives" | "whales" => Yields {
            production: 200,
            ..Yields::ZERO
        },
        "mercury" | "tea" => Yields {
            science: 300,
            ..Yields::ZERO
        },
        "turtles" => Yields {
            science: 500,
            ..Yields::ZERO
        },
        _ => Yields::ZERO,
    }
}
pub fn monopoly_tourism_percent(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    if !game.systems.culture.corporations.enabled {
        return 0;
    }
    let mut total = 0;
    for (key, r) in &rules.resources {
        if r.class != ResourceClass::Luxury {
            continue;
        }
        let all = game
            .board
            .plots
            .iter()
            .filter(|t| t.resource.as_ref() == Some(key))
            .count();
        let own = control_count(rules, game, actor, key);
        if all == 0 || own * 100 < all * 60 {
            continue;
        }
        let without = game
            .players
            .iter()
            .filter(|(id, p)| {
                *id != actor
                    && p.alive
                    && p.kind == PlayerKind::Major
                    && control_count(rules, game, *id, key) == 0
            })
            .count();
        let active = game.board.plots.iter().any(|t| {
            t.owner == Some(actor)
                && t.resource.as_ref() == Some(key)
                && t.improvement
                    .as_ref()
                    .is_some_and(|i| i.kind == "industry" || i.kind == "corporation")
        });
        total += own as i32 * without as i32 * if active { 3 } else { 1 };
    }
    total
}
pub fn install_corporation_rules(rules: &mut Ruleset) {
    for (kind, name, tech) in [
        ("industry", "Industry", "currency"),
        ("corporation", "Corporation", "economics"),
    ] {
        rules.improvements.insert(
            kind.into(),
            ImprovementDef {
                tourism: 0,
                adjacency_effects: Vec::new(),
                forbidden_features: Vec::new(),
                work_target: Default::default(),
                disallow_adjacent_same_kind: false,
                can_pillage: true,
                can_remove: true,
                workable: true,
                name: name.into(),
                requirements: Requirements {
                    technology: Some(tech.into()),
                    ..Requirements::default()
                },
                ..ImprovementDef::default()
            },
        );
    }
    rules.projects.insert(
        "create_product".into(),
        ProjectDef {
            name: "Create New Product".into(),
            cost: 50000,
            district: Some("city_center".into()),
            requirements: Requirements {
                technology: Some("economics".into()),
                ..Requirements::default()
            },
            ..ProjectDef::default()
        },
    );
}
/// Flat income from monopolies is independent of modifiable city yields.
pub fn monopoly_gold(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    if !game.systems.culture.corporations.enabled {
        return 0;
    }
    let mut income = 0;
    let mut any = false;
    for (key, r) in &rules.resources {
        if r.class != ResourceClass::Luxury {
            continue;
        }
        let all = game
            .board
            .plots
            .iter()
            .filter(|t| t.resource.as_ref() == Some(key))
            .count();
        if all == 0 {
            continue;
        }
        let own = control_count(rules, game, actor, key);
        if own * 100 < all * 60 {
            continue;
        }
        any = true;
        income += if own == all {
            2500
        } else if own * 100 >= all * 75 {
            1000
        } else {
            500
        };
    }
    if any {
        let partners: BTreeSet<_> = game
            .trade_routes
            .iter()
            .filter(|(_, r)| r.owner == actor)
            .filter_map(|(_, r)| game.cities.get(r.destination))
            .filter(|c| {
                c.owner != actor
                    && game
                        .players
                        .get(c.owner)
                        .is_some_and(|p| p.kind == PlayerKind::Major)
            })
            .map(|c| c.owner)
            .collect();
        income += partners.len() as i32 * 500;
    }
    income
}
