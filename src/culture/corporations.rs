//! Optional Monopolies and Corporations economy, reconstructed from public rules.
use super::*;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::research::membership::TechnologyId;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CorporationState {
    pub enabled: bool,
    pub products_created: BTreeMap<ResourceKind, u32>,
    pub pending_products: BTreeMap<CityId, u32>,
    pub product_resources: BTreeMap<u32, ResourceKind>,
}
fn tile_city(game: &Game, plot: PlotId) -> Option<CityId> {
    game.cities
        .iter()
        .find(|(_, c)| c.territory.contains(&plot))
        .map(|(id, _)| id)
}
fn resource(game: &Game, plot: PlotId) -> Option<ResourceKind> {
    game.board.get(plot)?.resource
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
pub(super) fn control_count(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    key: ResourceKind,
) -> usize {
    game.board
        .plots
        .iter()
        .enumerate()
        .filter(|&(index, tile)| {
            tile.resource == Some(key)
                && tile.owner.is_some_and(|owner| {
                    controls_connected_deposit(rules, game, actor, owner, PlotId(index as u32))
                })
        })
        .count()
}
fn city_has(game: &Game, city: CityId, kind: ImprovementKind) -> bool {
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
    let Some(key) = tile.resource else {
        return false;
    };
    let Some(city) = tile_city(game, plot) else {
        return false;
    };
    game.systems.culture.corporations.enabled
        && game.players.get(actor).is_some_and(|p| {
            p.technologies
                .contains(&crate::research::membership::TechnologyId::Currency)
                && p.visible.contains(&plot)
        })
        && owned(game, actor, city)
        && tile.owner == Some(actor)
        && industry_site(rules, tile)
        && !crate::environment::flood_at(game, plot)
        && crate::resources::resource_revealed(rules, game, actor, key)
        && crate::engine::workers::unrestricted(game, plot)
        && game.units.get(unit).is_some_and(|u| {
            u.owner == actor
                && u.plot == plot
                && u.kind == UnitKind::Builder
                && !u.movement.is_empty()
                && u.charges > 0
        })
        && rules
            .resources
            .get(key)
            .is_some_and(|r| r.class == ResourceClass::Luxury)
        && control_count(rules, game, actor, key) >= 2
        && !city_has(game, city, ImprovementKind::Industry)
        && !city_has(game, city, ImprovementKind::Corporation)
        && !game.board.plots.iter().any(|t| {
            t.owner == Some(actor)
                && t.resource == Some(key)
                && t.improvement.as_ref().is_some_and(|i| {
                    i.kind == ImprovementKind::Industry || i.kind == ImprovementKind::Corporation
                })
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
        .filter(|t| t.resource == Some(key))
        .count();
    game.systems.culture.corporations.enabled
        && game.players.get(actor).is_some_and(|p| {
            p.technologies
                .contains(&crate::research::membership::TechnologyId::Economics)
        })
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
                    && p.definition().class == Class::Merchant
            })
        && game
            .board
            .get(plot)
            .and_then(|t| t.improvement.as_ref())
            .is_some_and(|i| i.kind == ImprovementKind::Industry && !i.pillaged)
        && control_count(rules, game, actor, key) >= map_count.min(3)
        && !city_has(game, city, ImprovementKind::Corporation)
        && !game.board.plots.iter().any(|t| {
            t.resource == Some(key)
                && t.improvement
                    .as_ref()
                    .is_some_and(|i| i.kind == ImprovementKind::Corporation)
        })
}
pub fn build_industry(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
) {
    game.install_improvement(plot, ImprovementKind::Industry, actor);
    consume_unit(rules, game, unit);
}
pub fn create_corporation(rules: &Ruleset, game: &mut Game, person: u32, plot: PlotId) {
    let actor = game.systems.culture.people[person as usize].owner;
    game.install_improvement(plot, ImprovementKind::Corporation, actor);
    people::retire_person(rules, game, person as usize);
    people::on_person_expenditure(rules, game, actor, plot);
}
pub fn corporation_resource(game: &Game, city: CityId) -> Option<ResourceKind> {
    let c = game.cities.get(city)?;
    c.territory.iter().find_map(|p| {
        let t = game.board.get(*p)?;
        t.improvement
            .as_ref()
            .filter(|i| i.kind == ImprovementKind::Corporation && !i.pillaged)?;
        t.resource
    })
}
pub fn product_project_available(game: &Game, city: CityId) -> bool {
    game.systems.culture.corporations.enabled
        && corporation_resource(game, city).is_some_and(|key| {
            game.systems
                .culture
                .corporations
                .products_created
                .get(&key)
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
    let key = corporation_resource(game, city).unwrap();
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
        .insert(id, key);
    game.systems
        .culture
        .corporations
        .products_created
        .insert(key, number);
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
        .map(|i| i.kind)
    {
        Some(ImprovementKind::Industry) => Yields {
            food: 200,
            production: 200,
            gold: 100,
            ..Yields::ZERO
        },
        Some(ImprovementKind::Corporation) => Yields {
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
fn industry_bonus(key: ResourceKind) -> Option<(IndustryBonus, i32)> {
    match key {
        ResourceKind::Amber | ResourceKind::Dyes | ResourceKind::Incense | ResourceKind::Pearls => {
            Some((IndustryBonus::Faith, 25))
        }
        ResourceKind::Cocoa | ResourceKind::Honey | ResourceKind::Salt | ResourceKind::Sugar => {
            Some((IndustryBonus::Growth, 20))
        }
        ResourceKind::Coffee | ResourceKind::Silk | ResourceKind::Spices | ResourceKind::Wine => {
            Some((IndustryBonus::Culture, 20))
        }
        ResourceKind::Diamonds
        | ResourceKind::Jade
        | ResourceKind::Silver
        | ResourceKind::Truffles => Some((IndustryBonus::Gold, 25)),
        ResourceKind::Gypsum | ResourceKind::Marble => Some((IndustryBonus::Buildings, 30)),
        ResourceKind::Mercury | ResourceKind::Tea | ResourceKind::Turtles => {
            Some((IndustryBonus::Science, 15))
        }
        _ => None,
    }
}
pub fn corporation_city_bonus(game: &Game, city: CityId, key: IndustryBonus) -> i32 {
    corporation_city_bonuses(game, city, key).sum()
}

pub(crate) fn corporation_city_bonuses(
    game: &Game,
    city: CityId,
    key: IndustryBonus,
) -> impl Iterator<Item = i32> + '_ {
    let enabled = game.systems.culture.corporations.enabled && game.cities.contains(city);
    let improvements = game
        .cities
        .get(city)
        .filter(|_| enabled)
        .into_iter()
        .flat_map(|c| &c.territory)
        .filter_map(move |&plot| {
            let tile = game.board.get(plot)?;
            let improvement = tile.improvement.as_ref().filter(|i| !i.pillaged)?;
            let (kind, amount) = industry_bonus(tile.resource?)?;
            match improvement.kind {
                ImprovementKind::Industry if kind == key => Some(amount),
                ImprovementKind::Corporation if kind == key => Some(amount * 2),
                _ => None,
            }
        });
    let products = enabled
        .then_some(game.systems.culture.works.as_slice())
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(move |(id, work)| {
            let id = id as u32;
            if work.kind != WorkKind::Product
                || work.location.city() != Some(city)
                || game.systems.culture.destroyed_works.contains(&id)
            {
                return None;
            }
            let resource = game
                .systems
                .culture
                .corporations
                .product_resources
                .get(&id)?;
            let (kind, amount) = industry_bonus(*resource)?;
            (kind == key).then_some(amount)
        });
    improvements.chain(products)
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
    match *key {
        ResourceKind::Amber
        | ResourceKind::Coffee
        | ResourceKind::Jade
        | ResourceKind::Marble
        | ResourceKind::Silk => Yields {
            culture: 300,
            ..Yields::ZERO
        },
        ResourceKind::Citrus
        | ResourceKind::Furs
        | ResourceKind::Honey
        | ResourceKind::Salt
        | ResourceKind::Spices
        | ResourceKind::Sugar
        | ResourceKind::Wine => Yields {
            food: 300,
            ..Yields::ZERO
        },
        ResourceKind::Cocoa
        | ResourceKind::Cotton
        | ResourceKind::Diamonds
        | ResourceKind::Silver
        | ResourceKind::Truffles => Yields {
            gold: 600,
            ..Yields::ZERO
        },
        ResourceKind::Dyes
        | ResourceKind::Incense
        | ResourceKind::Pearls
        | ResourceKind::Tobacco => Yields {
            faith: 400,
            ..Yields::ZERO
        },
        ResourceKind::Gypsum
        | ResourceKind::Ivory
        | ResourceKind::Olives
        | ResourceKind::Whales => Yields {
            production: 200,
            ..Yields::ZERO
        },
        ResourceKind::Mercury | ResourceKind::Tea => Yields {
            science: 300,
            ..Yields::ZERO
        },
        ResourceKind::Turtles => Yields {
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
    for (key, r) in rules.resources.iter() {
        if r.class != ResourceClass::Luxury {
            continue;
        }
        let all = game
            .board
            .plots
            .iter()
            .filter(|t| t.resource == Some(key))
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
                && t.resource == Some(key)
                && t.improvement.as_ref().is_some_and(|i| {
                    i.kind == ImprovementKind::Industry || i.kind == ImprovementKind::Corporation
                })
        });
        total += own as i32 * without as i32 * if active { 3 } else { 1 };
    }
    total
}
pub fn install_corporation_rules(rules: &mut Ruleset) {
    for (kind, name, tech) in [
        (
            ImprovementKind::Industry,
            "Industry",
            TechnologyId::Currency,
        ),
        (
            ImprovementKind::Corporation,
            "Corporation",
            TechnologyId::Economics,
        ),
    ] {
        rules.improvements.insert(
            kind,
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
                    technology: Some(tech),
                    ..Requirements::default()
                },
                ..ImprovementDef::default()
            },
        );
    }
    rules.projects.insert(
        ProjectKind::CreateProduct,
        ProjectDef {
            name: "Create New Product".into(),
            cost: 50000,
            district: Some(DistrictKind::CityCenter),
            requirements: Requirements {
                technology: Some(TechnologyId::Economics),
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
    for (key, r) in rules.resources.iter() {
        if r.class != ResourceClass::Luxury {
            continue;
        }
        let all = game
            .board
            .plots
            .iter()
            .filter(|t| t.resource == Some(key))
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
