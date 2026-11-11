use super::*;
use crate::civilization::{ContentKind, is_kind};
use crate::ordinary_content::{BuildingEffect, PolicyEffect, TradeScope, WonderEffect};
use crate::yields::Yields;
fn family(rules: &Ruleset, actual: &str, base: &str) -> bool {
    is_kind(rules, ContentKind::District, actual, base)
}
fn districts(rules: &Ruleset, game: &Game, city: CityId, foreign: bool) -> Yields {
    let mut out = if foreign {
        Yields {
            gold: 300,
            ..Yields::ZERO
        }
    } else {
        Yields {
            food: 100,
            production: 100,
            ..Yields::ZERO
        }
    };
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    for d in c
        .districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .filter(|d| crate::production::district_operational(d))
    {
        let is = |key| family(rules, &d.kind, key);
        if foreign {
            if is("campus") {
                out.science += 100;
            } else if is("holy_site") {
                out.faith += 100;
            } else if is("theater_square") {
                out.culture += 100;
            } else if is("commercial_hub") || is("harbor") {
                out.gold += 300;
            } else if is("industrial_zone") || is("encampment") {
                out.production += 100;
            } else if is("entertainment_complex") || is("water_park") {
                out.food += 100;
            } else if is("government_plaza") {
                out.gold += 200;
            } else if is("diplomatic_quarter") {
                out.culture += 100;
            }
        } else if is("campus")
            || is("holy_site")
            || is("theater_square")
            || is("entertainment_complex")
            || is("water_park")
        {
            out.food += 100;
        } else if is("industrial_zone") || is("encampment") || is("commercial_hub") || is("harbor")
        {
            out.production += 100;
        } else if is("government_plaza") || is("diplomatic_quarter") {
            out.food += 100;
            out.production += 100;
        }
    }
    out
}
fn friendly_trade(game: &Game, owner: PlayerId, destination: PlayerId) -> bool {
    crate::diplomacy::alliance(game, owner, destination).is_some()
        || crate::diplomacy::suzerain(game, destination) == Some(owner)
}
fn scope_matches(game: &Game, owner: PlayerId, destination: PlayerId, scope: TradeScope) -> bool {
    match scope {
        TradeScope::All => true,
        TradeScope::Domestic => owner == destination,
        TradeScope::International => owner != destination,
        TradeScope::Ally => crate::diplomacy::alliance(game, owner, destination).is_some(),
        TradeScope::AllyOrSuzerain => friendly_trade(game, owner, destination),
        TradeScope::CityState => game
            .players
            .get(destination)
            .is_some_and(|p| p.kind == PlayerKind::CityState),
    }
}
fn shared_policy_yields(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    destination: PlayerId,
    incoming: bool,
) -> Yields {
    let mut out = Yields::ZERO;
    for e in crate::ordinary_content::active_policy_effects(rules, game, owner) {
        if let PolicyEffect::TradeYields {
            scope,
            origin,
            destination: target,
        } = e
            && scope_matches(game, owner, destination, *scope)
        {
            out += if incoming { *target } else { *origin };
        }
    }
    if owner != destination
        && friendly_trade(game, owner, destination)
        && game
            .players
            .get(owner)
            .is_some_and(|p| p.active_government() == Some("democracy"))
    {
        out.food += 400;
        out.production += 400;
    }
    out
}
/// Current district yields and modifiers are recomputed, rather than frozen when selected.
pub fn route_yields(rules: &Ruleset, game: &Game, route: &TradeRoute) -> Yields {
    route_yields_for_viewer(rules, game, route, None).0
}

pub(super) fn route_yields_for_viewer(
    rules: &Ruleset,
    game: &Game,
    route: &TradeRoute,
    viewer: Option<PlayerId>,
) -> (Yields, bool) {
    let (Some(a), Some(b), Some(p)) = (
        game.cities.get(route.origin),
        game.cities.get(route.destination),
        game.players.get(route.owner),
    ) else {
        return (Yields::ZERO, true);
    };
    if !route_operational(game, route) {
        return (Yields::ZERO, true);
    }
    let foreign = a.owner != b.owner;
    let mut out = districts(rules, game, route.destination, foreign);
    if foreign && let Some(state) = game.systems.diplomacy.city_states.get(&b.owner) {
        use crate::diplomacy::CityStateCategory::*;
        let yield_amount = match state.category {
            Scientific => &mut out.science,
            Cultural => &mut out.culture,
            Religious => &mut out.faith,
            Militaristic | Industrial => &mut out.production,
            Trade => &mut out.gold,
        };
        let percent = crate::congress::citystate_route_yield_percent(game, state.category);
        *yield_amount = (i64::from(*yield_amount) * i64::from(100 + percent) / 100)
            .clamp(0, i64::from(i32::MAX)) as i32;
    }
    if foreign && !route.path.is_empty() {
        let score: usize = route
            .path
            .iter()
            .enumerate()
            .skip(1)
            .filter_map(|(index, id)| game.board.get(*id).map(|tile| (index, *id, tile)))
            .map(|(index, plot, t)| {
                if t.improvement.as_ref().is_some_and(|i| {
                    !i.pillaged && matches!(i.kind.as_str(), "mountain_tunnel" | "qhapaq_nan")
                }) {
                    15
                } else if crate::bridges::deck(rules, game, plot)
                    || matches!(t.terrain, Terrain::Coast | Terrain::Ocean)
                    || t.road == crate::RouteTier::Railroad
                    || route.domain_at(game, index) == RouteDomain::Sea
                        && crate::canals::naval_passage(rules, game, plot)
                {
                    2
                } else {
                    0
                }
            })
            .sum();
        let percent = (100 * score / (route.path.len() - 1).max(1)).min(100) as i32;
        out.gold = out.gold * (100 + percent) / 100;
    }
    // A post contributes once per distinct visited city, including the destination.
    let posts: BTreeSet<_> = route
        .path
        .iter()
        .skip(1)
        .filter_map(|plot| game.board.get(*plot)?.city)
        .filter(|city| {
            game.systems
                .trade
                .trading_posts
                .get(city)
                .is_some_and(|owners| owners.contains(&route.owner))
        })
        .collect();
    out.gold += posts.len() as i32
        * if crate::civilization::traits::has(
            rules,
            p,
            crate::civilization::traits::Trait::RoadsRome,
        ) {
            200
        } else {
            100
        };
    if crate::diplomacy::has_suzerain_ability(
        game,
        route.owner,
        crate::diplomacy::SuzerainAbility::BandarBrunei,
    ) {
        out.gold += 100
            * posts
                .iter()
                .filter(|city| {
                    game.cities
                        .get(**city)
                        .is_some_and(|c| c.owner != route.owner)
                })
                .count() as i32;
    }
    if crate::diplomacy::has_suzerain_ability(
        game,
        route.owner,
        crate::diplomacy::SuzerainAbility::Hunza,
    ) {
        out.gold += 100 * (route.path.len().saturating_sub(1) / 5) as i32;
    }
    let traits = crate::civilization::complete::bilateral_trade_yields(
        rules,
        game,
        route.origin,
        route.destination,
        viewer,
    );
    out += traits.origin;
    out += crate::civilization::trade_yields(rules, p, foreign);
    out += crate::civilization::traits::contextual_trade_yields(
        rules,
        game,
        route.origin,
        route.destination,
    );
    out +=
        crate::culture::person_trade_yields(rules, game, a.owner, route.origin, route.destination);
    out += crate::diplomacy::alliance_trade_yields(game, a.owner, b.owner);
    out += crate::diplomacy::citystate_route_yields(game, route.origin, route.destination);
    out += crate::diplomacy::citystate_route_resource_yields(
        rules,
        game,
        route.origin,
        route.destination,
    );
    out += crate::environment::dedication_trade_yields(rules, game, a.owner, route.destination);
    out += crate::congress::trade_yields(game, b.owner);
    out.production += crate::congress::emergency_trade_production(game, a.owner, b.owner);
    out.gold += crate::congress::emergency_citystate_trade_gold(game, a.owner, route.destination);
    for effect in crate::ordinary_content::building_effects(rules, game, route.origin) {
        if let BuildingEffect::OriginTradeYields { scope, yields } = effect
            && scope_matches(game, a.owner, b.owner, scope)
        {
            out += yields;
        }
    }
    out += shared_policy_yields(rules, game, a.owner, b.owner, false);
    if foreign {
        out.gold += crate::geography::trade_gold_bonus(game, route.origin);
    }
    for effect in crate::ordinary_content::active_policy_effects(rules, game, route.owner) {
        match effect {
            PolicyEffect::TradeResourceGold(amount) if foreign => {
                out.gold += amount
                    * b.territory
                        .iter()
                        .filter_map(|id| game.board.get(*id).map(|t| (*id, t)))
                        .filter(|(id, t)| {
                            t.owner == Some(b.owner)
                                && crate::resources::connected_site_deposit(rules, game, *id)
                                    .is_some()
                                && t.resource
                                    .as_ref()
                                    .and_then(|key| rules.resources.get(key))
                                    .is_some_and(|r| {
                                        matches!(
                                            r.class,
                                            crate::rules::ResourceClass::Luxury
                                                | crate::rules::ResourceClass::Strategic
                                        )
                                    })
                        })
                        .count() as i32
            }
            PolicyEffect::TradeDestinationDistrictGold(amount) => {
                out.gold += amount
                    * b.districts
                        .iter()
                        .filter_map(|id| game.districts.get(*id))
                        .filter(|d| {
                            crate::production::district_operational(d)
                                && rules.districts.get(&d.kind).is_some_and(|d| d.specialty)
                        })
                        .count() as i32
            }
            _ => {}
        }
    }
    for (_, city, effect) in crate::ordinary_content::wonder_effects(rules, game, route.owner) {
        if city != route.origin {
            continue;
        }
        match *effect {
            WonderEffect::CityTradeGoldPerBonus(amount) => {
                out.gold += amount
                    * a.territory
                        .iter()
                        .filter_map(|id| game.board.get(*id))
                        .filter(|t| {
                            t.resource
                                .as_ref()
                                .and_then(|key| rules.resources.get(key))
                                .is_some_and(|r| r.class == crate::rules::ResourceClass::Bonus)
                        })
                        .count() as i32
            }
            WonderEffect::CityTradeGoldPerDestinationLuxury(amount) if foreign => {
                out.gold += amount
                    * b.territory
                        .iter()
                        .filter_map(|id| game.board.get(*id))
                        .filter(|t| {
                            t.owner == Some(b.owner)
                                && crate::resources::connected_deposit(rules, t).is_some()
                                && t.resource
                                    .as_ref()
                                    .and_then(|key| rules.resources.get(key))
                                    .is_some_and(|r| r.class == crate::rules::ResourceClass::Luxury)
                        })
                        .count() as i32
            }
            _ => {}
        }
    }
    if foreign {
        for (_, city, effect) in crate::ordinary_content::wonder_effects(rules, game, b.owner) {
            if city == route.destination
                && let WonderEffect::CityTradeIncomingForeign(yields) = *effect
            {
                out += yields;
            }
        }
    }
    if !foreign
        && game.players.get(b.owner).is_some_and(|p| {
            p.governors.iter().any(|g| {
                g.city == Some(route.destination)
                    && g.kind == "magnus"
                    && g.established_turn <= game.turn
                    && g.promotions.contains("surplus_logistics")
            })
        })
    {
        out.food += 200;
    }
    if crate::culture::culturally_dominates(game, route.owner, b.owner) {
        out.gold += 400;
    }
    let policy_percent: i32 =
        crate::ordinary_content::active_policy_effects(rules, game, route.owner)
            .filter_map(|effect| {
                if let PolicyEffect::TradeYieldPercent { scope, percent } = effect
                    && scope_matches(game, route.owner, b.owner, *scope)
                {
                    Some(percent)
                } else {
                    None
                }
            })
            .sum();
    (
        p.generated_yields(
            out.scale_percent((100 + policy_percent).max(0))
                .scale_percent(crate::civilization::complete::trade_percent(
                    rules,
                    game,
                    route.origin,
                    route.destination,
                )),
        ),
        traits.origin_complete,
    )
}
/// Yield effects paid to destination and intermediate cities, once per route.
pub fn incoming_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let mut out = Yields::ZERO;
    for (_, r) in game.trade_routes.iter() {
        if !route_operational(game, r) {
            continue;
        }
        if r.destination == city {
            out += crate::civilization::complete::bilateral_trade_yields(
                rules,
                game,
                r.origin,
                r.destination,
                None,
            )
            .destination;
            for (_, wonder_city, effect) in
                crate::ordinary_content::wonder_effects(rules, game, c.owner)
            {
                if wonder_city != city {
                    continue;
                }
                match *effect {
                    WonderEffect::CityTradeIncoming(yields) => out += yields,
                    WonderEffect::CityTradeIncomingDomestic(yields) if r.owner == c.owner => {
                        out += yields
                    }
                    _ => {}
                }
            }
        }
        if r.owner == c.owner {
            continue;
        }
        if r.destination == city {
            out += crate::diplomacy::alliance_incoming_yields(game, c.owner, r.owner);
            out += shared_policy_yields(rules, game, r.owner, c.owner, true);
        }
        if r.path.iter().skip(1).any(|plot| *plot == c.plot) {
            out.gold += 100;
        }
    }
    game.players
        .get(c.owner)
        .map_or(out, |p| p.generated_yields(out))
}

/// Also used by income queries before deferred route cleanup runs. Candidate
/// previews have a living idle trader but are not yet in the route store.
fn route_operational(game: &Game, route: &TradeRoute) -> bool {
    let (Some(a), Some(b), Some(p), Some(unit)) = (
        game.cities.get(route.origin),
        game.cities.get(route.destination),
        game.players.get(route.owner),
        game.units.get(route.trader),
    ) else {
        return false;
    };
    a.owner == route.owner
        && p.alive
        && unit.owner == route.owner
        && unit.kind == "trader"
        && unit.hp > 0
        && game.players.get(b.owner).is_some_and(|p| p.alive)
        && !crate::systems::is_at_war(game, route.owner, b.owner)
        && crate::congress::trade_allowed(game, route.owner, b.owner)
}
