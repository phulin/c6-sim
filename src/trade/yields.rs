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
    if owner != destination && friendly_trade(game, owner, destination) {
        out += crate::government::abilities(rules, game, owner)
            .map_or(Yields::ZERO, |a| a.friendly_trade_yields);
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
                    || t.operational_route() == crate::RouteTier::Railroad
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
        .filter(|&city| has_post(game, city, route.owner))
        .collect();
    out.gold += 100 * posts.len() as i32;
    let roads_to_rome =
        crate::civilization::traits::has(rules, p, crate::civilization::traits::Trait::RoadsRome);
    let bandar_brunei = crate::diplomacy::has_suzerain_ability(
        game,
        route.owner,
        crate::diplomacy::SuzerainAbility::BandarBrunei,
    );
    if roads_to_rome || bandar_brunei {
        out.gold += 100
            * posts
                .iter()
                .filter_map(|&city| game.cities.get(city))
                .filter(|city| {
                    if city.owner == route.owner {
                        roads_to_rome
                    } else {
                        bandar_brunei
                    }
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
        out.gold += crate::religion::religious_community_trade_gold(rules, game, a);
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
                        .filter_map(|&id| game.board.get(id).map(|t| (id, t)))
                        .filter(|&(id, t)| {
                            t.owner == Some(a.owner)
                                && t.resource
                                    .as_ref()
                                    .and_then(|key| rules.resources.get(key))
                                    .is_some_and(|r| r.class == crate::rules::ResourceClass::Bonus)
                                && game.board.distance(a.plot, id).is_some_and(|d| d <= 3)
                        })
                        .count() as i32
            }
            WonderEffect::CityTradeGoldPerDestinationLuxury(amount) if foreign => {
                out.gold += amount
                    * b.territory
                        .iter()
                        .filter(|&&id| {
                            game.board.get(id).is_some_and(|t| t.owner == Some(b.owner))
                                && crate::resources::connected_deposit(rules, game, id).is_some_and(
                                    |key| {
                                        rules.resources[key].class
                                            == crate::rules::ResourceClass::Luxury
                                    },
                                )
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

#[derive(Clone, Copy)]
struct IncomingRoute<'a> {
    route: &'a TradeRoute,
    passes_city: bool,
}

struct IndexedCityRoutes<'a> {
    city: &'a City,
    outgoing: Vec<&'a TradeRoute>,
    incoming: Vec<IncomingRoute<'a>>,
}

/// Live route sources for the requested cities, in Trade Route ID order.
pub(crate) struct CityTradeRouteIndex<'a> {
    game: &'a Game,
    by_city: BTreeMap<CityId, IndexedCityRoutes<'a>>,
}

impl<'a> CityTradeRouteIndex<'a> {
    pub(crate) fn new(game: &'a Game, cities: &[CityId]) -> Self {
        let mut by_city = BTreeMap::new();
        let mut routes = game.trade_routes.iter().peekable();
        if routes.peek().is_none() {
            return Self { game, by_city };
        }
        for &id in cities {
            if let Some(city) = game.cities.get(id) {
                by_city.entry(id).or_insert_with(|| IndexedCityRoutes {
                    city,
                    outgoing: Vec::new(),
                    incoming: Vec::new(),
                });
            }
        }
        let mut by_plot: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (&id, city_routes) in &by_city {
            by_plot
                .entry(city_routes.city.plot)
                .or_default()
                .push((id, city_routes.city.owner));
        }
        let only_owner = by_city
            .values()
            .next()
            .map(|routes| routes.city.owner)
            .filter(|&owner| by_city.values().all(|routes| routes.city.owner == owner));
        for (_, route) in routes {
            if !route_operational(game, route) {
                continue;
            }
            if let Some(city) = by_city.get_mut(&route.origin) {
                city.outgoing.push(route);
            }
            // A destination can also receive passage Gold, once even if the path revisits it.
            let mut recipients = BTreeMap::new();
            if by_city.contains_key(&route.destination) {
                recipients.insert(route.destination, false);
            }
            if only_owner != Some(route.owner) {
                for plot in route.path.iter().skip(1) {
                    for &(id, owner) in by_plot.get(plot).into_iter().flatten() {
                        if route.owner != owner {
                            recipients.insert(id, true);
                        }
                    }
                }
            }
            for (id, passes_city) in recipients {
                by_city
                    .get_mut(&id)
                    .unwrap()
                    .incoming
                    .push(IncomingRoute { route, passes_city });
            }
        }
        Self { game, by_city }
    }

    pub(crate) fn add_yields(&self, rules: &Ruleset, id: CityId, yields: &mut Yields) {
        let Some(routes) = self.by_city.get(&id) else {
            return;
        };
        // Each outgoing route adds into the running city total, where addition saturates.
        for route in &routes.outgoing {
            *yields += route_yields(rules, self.game, route);
        }
        *yields += sum_incoming_yields(
            rules,
            self.game,
            id,
            routes.city,
            routes.incoming.iter().copied(),
        );
    }
}

/// Yield effects paid to destination and intermediate cities, once per route.
pub fn incoming_yields(rules: &Ruleset, game: &Game, id: CityId) -> Yields {
    let Some(city) = game.cities.get(id) else {
        return Yields::ZERO;
    };
    let routes = game.trade_routes.iter().filter_map(|(_, route)| {
        if !route_operational(game, route) {
            return None;
        }
        let passes_city =
            route.owner != city.owner && route.path.iter().skip(1).any(|plot| *plot == city.plot);
        (route.destination == id || passes_city).then_some(IncomingRoute { route, passes_city })
    });
    sum_incoming_yields(rules, game, id, city, routes)
}

fn sum_incoming_yields<'a>(
    rules: &Ruleset,
    game: &Game,
    id: CityId,
    city: &City,
    routes: impl Iterator<Item = IncomingRoute<'a>>,
) -> Yields {
    let mut out = Yields::ZERO;
    for IncomingRoute { route, passes_city } in routes {
        if route.destination == id {
            out += crate::civilization::complete::bilateral_trade_yields(
                rules,
                game,
                route.origin,
                route.destination,
                None,
            )
            .destination;
            for (_, wonder_city, effect) in
                crate::ordinary_content::wonder_effects(rules, game, city.owner)
            {
                if wonder_city != id {
                    continue;
                }
                match *effect {
                    WonderEffect::CityTradeIncoming(yields) => out += yields,
                    WonderEffect::CityTradeIncomingDomestic(yields)
                        if route.owner == city.owner =>
                    {
                        out += yields
                    }
                    _ => {}
                }
            }
        }
        if route.owner == city.owner {
            continue;
        }
        if route.destination == id {
            out += crate::diplomacy::alliance_incoming_yields(game, city.owner, route.owner);
            out += shared_policy_yields(rules, game, route.owner, city.owner, true);
        }
        if passes_city {
            out.gold += 100;
        }
    }
    game.players
        .get(city.owner)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        congress::{Enactment, Resolution, Side, Target},
        content::stock_ruleset,
        hex::Board,
        query::{city_yields, owner_city_yields},
        setup::{GameConfig, new_game},
    };

    fn fixture() -> (Ruleset, Game) {
        let rules = stock_ruleset();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap();
        game.board = Board::new(4, 1, false, Plot::default());
        for (_, player) in game.players.iter_mut() {
            player.civilization = "america".into();
            player.leader = "teddy_roosevelt".into();
        }
        (rules, game)
    }

    fn city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
        let id = game.cities.insert(City {
            owner,
            founder: owner,
            plot,
            population: 1,
            loyalty: 100,
            territory: [plot].into(),
            ..Default::default()
        });
        let center = game.districts.insert(District {
            city: id,
            kind: "city_center".into(),
            plot,
            ..Default::default()
        });
        game.cities.get_mut(id).unwrap().districts.push(center);
        let tile = game.board.get_mut(plot).unwrap();
        tile.city = Some(id);
        tile.district = Some(center);
        tile.owner = Some(owner);
        game.players.get_mut(owner).unwrap().cities.push(id);
        id
    }

    fn route(game: &mut Game, origin: CityId, destination: CityId, path: &[u32]) -> TradeRouteId {
        let city = game.cities.get(origin).unwrap();
        let trader = game.units.insert(Unit {
            owner: city.owner,
            kind: "trader".into(),
            plot: city.plot,
            hp: 100,
            ..Default::default()
        });
        game.trade_routes.insert(TradeRoute {
            owner: city.owner,
            origin,
            destination,
            trader,
            path: path.iter().copied().map(PlotId).collect(),
            path_domains: Vec::new(),
            path_index: 0,
            returning: false,
            elapsed_turns: 0,
        })
    }

    #[test]
    fn batch_city_yields_match_live_routes_and_foreign_passage() {
        let (rules, mut game) = fixture();
        let owner = PlayerId(0);
        let foreign_owner = PlayerId(1);
        let origin = city(&mut game, owner, PlotId(0));
        let passage = city(&mut game, foreign_owner, PlotId(1));
        let domestic = city(&mut game, owner, PlotId(2));
        let foreign = city(&mut game, foreign_owner, PlotId(3));
        game.players.get_mut(foreign_owner).unwrap().leader = "cleopatra".into();
        route(&mut game, origin, domestic, &[0, 1, 2]);
        let repeated = route(&mut game, origin, foreign, &[0, 1, 0, 1, 2, 3]);
        // Destination effects also apply to routes whose saved path is empty.
        route(&mut game, origin, foreign, &[]);

        let ids = [passage, origin, CityId(99), foreign, domestic, passage];
        let assert_routes = |game: &Game, passage_gold, destination_gold| {
            let expected: Vec<_> = [passage, origin, foreign, domestic, passage]
                .into_iter()
                .map(|id| (id, city_yields(&rules, game, id)))
                .collect();
            assert_eq!(
                owner_city_yields(&rules, game, owner, &ids).collect::<Vec<_>>(),
                expected
            );
            let index = CityTradeRouteIndex::new(game, &[passage, foreign]);
            for (id, gold) in [(passage, passage_gold), (foreign, destination_gold)] {
                let mut indexed = Yields::ZERO;
                index.add_yields(&rules, id, &mut indexed);
                assert_eq!(indexed, incoming_yields(&rules, game, id));
                assert_eq!(indexed.gold, gold);
            }
        };
        assert_routes(&game, 200, 500);

        game.diplomacy.relation_mut(owner, foreign_owner).at_war = true;
        assert_routes(&game, 100, 0);
        game.diplomacy.relation_mut(owner, foreign_owner).at_war = false;
        game.systems.congress.active.push(Enactment {
            resolution: Resolution::TradePolicy,
            side: Side::B,
            target: Target::Player(foreign_owner),
            expires: game.turn + 1,
        });
        assert_routes(&game, 100, 0);
        game.systems.congress.active.clear();

        let trader = game.trade_routes.get(repeated).unwrap().trader;
        game.units.get_mut(trader).unwrap().hp = 0;
        assert_routes(&game, 100, 200);
    }

    #[test]
    fn batch_outgoing_routes_saturate_against_running_city_yields_in_route_order() {
        let (mut rules, mut game) = fixture();
        let owner = PlayerId(0);
        let origin = city(&mut game, owner, PlotId(0));
        let foreign = city(&mut game, PlayerId(1), PlotId(2));
        let domestic = city(&mut game, owner, PlotId(1));
        let center = game.cities.get(origin).unwrap().districts[0];
        game.districts
            .get_mut(center)
            .unwrap()
            .buildings
            .install("monument".into());
        let monument = rules.buildings.get_mut("monument").unwrap();
        monument.yields.faith = 250;
        for (scope, faith) in [
            (TradeScope::Domestic, i32::MAX),
            (TradeScope::International, -i32::MAX),
        ] {
            monument.effects.push(BuildingEffect::OriginTradeYields {
                scope,
                yields: Yields {
                    faith,
                    ..Yields::ZERO
                },
            });
        }
        assert!(city_yields(&rules, &game, origin).faith > 0);
        route(&mut game, origin, domestic, &[0, 1]);
        route(&mut game, origin, foreign, &[0, 1, 2]);
        let single = city_yields(&rules, &game, origin);
        assert_eq!(single.faith, 0);
        assert_eq!(
            owner_city_yields(&rules, &game, owner, &[origin, domestic]).next(),
            Some((origin, single))
        );
    }
}
