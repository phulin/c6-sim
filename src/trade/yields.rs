use super::*;
use crate::civilization::{ContentKind, is_kind};
use crate::diplomacy::{GovernorKind, Promotion};
use crate::model::DistrictKind;
use crate::modifier::{TradeRouteContext, TradeRouteEndpoint};
use crate::ordinary_content::{BuildingEffect, PolicyEffect, TradeScope};
use crate::yields::Yields;
fn family(rules: &Ruleset, actual: &str, base: &str) -> bool {
    is_kind(rules, ContentKind::District, actual, base)
}
fn district_yields(rules: &Ruleset, game: &Game, city: &City, foreign: bool) -> Yields {
    let districts = city
        .districts
        .iter()
        .filter_map(|&id| game.districts.get(id));
    if rules.id == crate::content::STOCK_RULESET_ID {
        // Completed districts still contribute when pillaged.
        return districts
            .filter(|district| {
                crate::production::district_completed(district)
                    && rules.districts.contains_key(district.kind)
            })
            .fold(Yields::ZERO, |total, district| {
                total + crate::standard_rules::district_trade_route_yields(district.kind, foreign)
            });
    }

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
    for d in districts.filter(|d| crate::production::district_operational(d)) {
        let is = |key| family(rules, d.kind.as_str(), key);
        if foreign {
            if is(DistrictKind::Campus.as_str()) {
                out.science += 100;
            } else if is(DistrictKind::HolySite.as_str()) {
                out.faith += 100;
            } else if is(DistrictKind::TheaterSquare.as_str()) {
                out.culture += 100;
            } else if is(DistrictKind::CommercialHub.as_str()) || is(DistrictKind::Harbor.as_str())
            {
                out.gold += 300;
            } else if is(DistrictKind::IndustrialZone.as_str())
                || is(DistrictKind::Encampment.as_str())
            {
                out.production += 100;
            } else if is(DistrictKind::EntertainmentComplex.as_str())
                || is(DistrictKind::WaterPark.as_str())
            {
                out.food += 100;
            } else if is(DistrictKind::GovernmentPlaza.as_str()) {
                out.gold += 200;
            } else if is(DistrictKind::DiplomaticQuarter.as_str()) {
                out.culture += 100;
            }
        } else if is(DistrictKind::Campus.as_str())
            || is(DistrictKind::HolySite.as_str())
            || is(DistrictKind::TheaterSquare.as_str())
            || is(DistrictKind::EntertainmentComplex.as_str())
            || is(DistrictKind::WaterPark.as_str())
        {
            out.food += 100;
        } else if is(DistrictKind::IndustrialZone.as_str())
            || is(DistrictKind::Encampment.as_str())
            || is(DistrictKind::CommercialHub.as_str())
            || is(DistrictKind::Harbor.as_str())
        {
            out.production += 100;
        } else if is(DistrictKind::GovernmentPlaza.as_str())
            || is(DistrictKind::DiplomaticQuarter.as_str())
        {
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
    if !route.is_operating(game) {
        return (Yields::ZERO, true);
    }
    let (yields, complete) = calculate_origin_yields(rules, game, route, viewer);
    let player = game.players.get(route.owner).unwrap();
    (player.generated_yields(yields), complete)
}

fn calculate_origin_yields(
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
    let foreign = a.owner != b.owner;
    let mut out = district_yields(rules, game, b, foreign);
    let district_gold = out.gold;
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
        let stock = rules.id == crate::content::STOCK_RULESET_ID;
        let score: usize = route
            .path
            .iter()
            .enumerate()
            .skip(1)
            .filter_map(|(index, id)| game.board.get(*id).map(|tile| (index, *id, tile)))
            .map(|(index, plot, t)| {
                let water = crate::query::is_water(t);
                let railroad = t.operational_route() == crate::RouteTier::Railroad;
                if stock {
                    let jump = game
                        .board
                        .distance(route.path[index - 1], plot)
                        .is_some_and(|distance| distance > 1);
                    let dual_surface =
                        t.city.is_none() && path::stock_dual_surface(rules, game, plot);
                    15 * (usize::from(jump) + usize::from(dual_surface))
                        + 2 * (usize::from(water) + usize::from(railroad))
                } else if t.improvement.as_ref().is_some_and(|i| {
                    !i.pillaged && matches!(i.kind.as_str(), "mountain_tunnel" | "qhapaq_nan")
                }) {
                    15
                } else if crate::bridges::deck(rules, game, plot)
                    || water
                    || railroad
                    || route.domain_at(game, index) == RouteDomain::Sea
                        && crate::canals::naval_passage(rules, game, plot)
                {
                    2
                } else {
                    0
                }
            })
            .sum();
        if stock {
            let ratio_q8 = (score.saturating_mul(256) / route.path.len()).min(256) as i64;
            let bonus = (i64::from(district_gold) * ratio_q8 / 256) as i32;
            out.gold = out.gold.saturating_add(bonus);
        } else {
            let percent = (100 * score / (route.path.len() - 1).max(1)).min(100) as i32;
            out.gold = out.gold * (100 + percent) / 100;
        }
    }
    // A post contributes once per distinct visited city, including the destination.
    let posts: BTreeSet<_> = route
        .path
        .iter()
        .skip(1)
        .filter_map(|plot| game.board.get(*plot)?.city)
        .filter(|&city| has_post(game, city, route.owner))
        .collect();
    let roads_to_rome =
        crate::civilization::traits::has(rules, p, crate::civilization::traits::Trait::RoadsRome);
    let bandar_brunei = crate::diplomacy::has_suzerain_ability(
        game,
        route.owner,
        crate::diplomacy::SuzerainAbility::BandarBrunei,
    );
    out.gold += 100
        * posts
            .into_iter()
            .filter_map(|city| game.cities.get(city))
            .map(|city| {
                if city.owner == route.owner {
                    i32::from(roads_to_rome)
                } else {
                    1 + i32::from(bandar_brunei)
                }
            })
            .sum::<i32>();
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
    let route_context = TradeRouteContext::new(route.origin, route.destination, foreign);
    crate::religion::add_follower_trade_yields(rules, game, a, route_context, &mut out);
    for effect in crate::ordinary_content::active_policy_effects(rules, game, route.owner) {
        match effect {
            PolicyEffect::TradeResourceGold(amount) => {
                route_context.add_legacy_policy_resource_gold(rules, game, *amount, &mut out);
            }
            PolicyEffect::TradeResourceModifier(rule) => {
                route_context.add_counted_gold_rule(rules, game, rule, &mut out);
            }
            PolicyEffect::TradeDestinationDistrictGold(amount) => {
                route_context
                    .add_legacy_policy_destination_district_gold(rules, game, *amount, &mut out);
            }
            _ => {}
        }
    }
    route_context.add_wonder_yields(rules, game, TradeRouteEndpoint::Origin, &mut out);
    if !foreign
        && game.players.get(b.owner).is_some_and(|p| {
            p.governors.iter().any(|g| {
                g.city == Some(route.destination)
                    && g.kind == GovernorKind::Magnus
                    && g.is_established(game.turn)
                    && g.promotions.contains_id(Promotion::SurplusLogistics)
            })
        })
    {
        out.food += 200;
    }
    if crate::culture::culturally_dominates(game, route.owner, b.owner) {
        out.gold = out.gold.saturating_add(400);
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
        out.scale_percent((100 + policy_percent).max(0))
            .scale_percent(crate::civilization::complete::trade_percent(
                rules,
                game,
                route.origin,
                route.destination,
            )),
        traits.origin_complete,
    )
}

pub(super) fn plunder_yields(rules: &Ruleset, game: &Game, route: &TradeRoute) -> (Yields, Yields) {
    let origin = calculate_origin_yields(rules, game, route, None).0;
    let mut destination = Yields::ZERO;
    if let Some(city) = game.cities.get(route.destination) {
        add_destination_yields(rules, game, route, city.owner, &mut destination);
    }
    (origin, destination)
}

#[derive(Clone, Copy)]
struct IncomingRoute<'a> {
    route: &'a TradeRoute,
    passes_city: bool,
}

struct IndexedCityRoutes {
    owner: PlayerId,
    plot: PlotId,
    outgoing: Vec<TradeRouteId>,
    incoming: Vec<(TradeRouteId, bool)>,
}

/// Route membership for the requested cities, in Trade Route ID order.
/// Eligibility and yields are read from the current game when used.
/// Rebuild the index after routes are started or their paths are advanced.
pub(crate) struct CityTradeRouteIndex {
    by_city: BTreeMap<CityId, IndexedCityRoutes>,
}

impl CityTradeRouteIndex {
    pub(crate) fn new(game: &Game, cities: &[CityId]) -> Self {
        let mut by_city = BTreeMap::new();
        let mut routes = game.trade_routes.iter().peekable();
        if routes.peek().is_none() {
            return Self { by_city };
        }
        let mut by_plot: BTreeMap<_, Vec<_>> = BTreeMap::new();
        let mut only_owner = None;
        let mut mixed_owners = false;
        for &id in cities {
            let Some(city) = game.cities.get(id) else {
                continue;
            };
            if let std::collections::btree_map::Entry::Vacant(entry) = by_city.entry(id) {
                entry.insert(IndexedCityRoutes {
                    owner: city.owner,
                    plot: city.plot,
                    outgoing: Vec::new(),
                    incoming: Vec::new(),
                });
                by_plot.entry(city.plot).or_default().push((id, city.owner));
                mixed_owners |= *only_owner.get_or_insert(city.owner) != city.owner;
            }
        }
        for (id, route) in routes {
            if let Some(city) = by_city.get_mut(&route.origin) {
                city.outgoing.push(id);
            }
            // A destination can also receive passage Gold, once even if the path revisits it.
            let mut recipients = BTreeMap::new();
            if by_city.contains_key(&route.destination) {
                recipients.insert(route.destination, false);
            }
            if mixed_owners || only_owner != Some(route.owner) {
                for plot in route.path.iter().skip(1) {
                    for &(id, owner) in by_plot.get(plot).into_iter().flatten() {
                        if route.owner != owner {
                            recipients.insert(id, true);
                        }
                    }
                }
            }
            for (city, passes_city) in recipients {
                by_city
                    .get_mut(&city)
                    .unwrap()
                    .incoming
                    .push((id, passes_city));
            }
        }
        Self { by_city }
    }

    /// Return false when the recipient needs a fresh route membership scan.
    pub(crate) fn add_yields(
        &self,
        rules: &Ruleset,
        game: &Game,
        id: CityId,
        yields: &mut impl std::ops::AddAssign<Yields>,
    ) -> bool {
        if self.by_city.is_empty() {
            return true;
        }
        let (Some(city), Some(routes)) = (game.cities.get(id), self.by_city.get(&id)) else {
            return false;
        };
        if routes.owner != city.owner || routes.plot != city.plot {
            return false;
        }
        // Each outgoing route adds into the running city total, where addition saturates.
        for route in routes
            .outgoing
            .iter()
            .filter_map(|&id| game.trade_routes.get(id))
        {
            *yields += route_yields(rules, game, route);
        }
        let incoming = routes.incoming.iter().filter_map(|&(id, passes_city)| {
            let route = game
                .trade_routes
                .get(id)
                .filter(|route| route.is_operating(game))?;
            Some(IncomingRoute { route, passes_city })
        });
        *yields += sum_incoming_yields(rules, game, id, city, incoming);
        true
    }
}

/// Yield effects paid to destination and intermediate cities, once per route.
pub fn incoming_yields(rules: &Ruleset, game: &Game, id: CityId) -> Yields {
    let Some(city) = game.cities.get(id) else {
        return Yields::ZERO;
    };
    let routes = game.trade_routes.iter().filter_map(|(_, route)| {
        if !route.is_operating(game) {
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
            add_destination_yields(rules, game, route, city.owner, &mut out);
        }
        if route.owner != city.owner && passes_city {
            out.gold += 100;
        }
    }
    game.players
        .get(city.owner)
        .map_or(out, |p| p.generated_yields(out))
}

fn add_destination_yields(
    rules: &Ruleset,
    game: &Game,
    route: &TradeRoute,
    owner: PlayerId,
    out: &mut Yields,
) {
    *out += crate::civilization::complete::bilateral_trade_yields(
        rules,
        game,
        route.origin,
        route.destination,
        None,
    )
    .destination;
    let foreign = route.owner != owner;
    TradeRouteContext::new(route.origin, route.destination, foreign).add_wonder_yields(
        rules,
        game,
        TradeRouteEndpoint::Destination,
        out,
    );
    if foreign {
        *out += crate::diplomacy::alliance_incoming_yields(game, owner, route.owner);
        *out += shared_policy_yields(rules, game, route.owner, owner, true);
    }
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
            kind: DistrictKind::CityCenter,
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
            started_turn: None,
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
        let index = CityTradeRouteIndex::new(&game, &[passage, foreign, origin]);
        let assert_routes = |game: &Game, passage_gold, destination_gold| {
            let expected: Vec<_> = [passage, origin, foreign, domestic, passage]
                .into_iter()
                .map(|id| (id, city_yields(&rules, game, id)))
                .collect();
            assert_eq!(
                owner_city_yields(&rules, game, owner, &ids).collect::<Vec<_>>(),
                expected
            );
            for (id, gold) in [(passage, passage_gold), (foreign, destination_gold)] {
                let mut indexed = Yields::ZERO;
                assert!(index.add_yields(&rules, game, id, &mut indexed));
                assert_eq!(indexed, incoming_yields(&rules, game, id));
                assert_eq!(indexed.gold, gold);
            }
        };
        assert_routes(&game, 200, 500);

        let origin_yields = |game: &Game| {
            let mut indexed = Yields::ZERO;
            assert!(index.add_yields(&rules, game, origin, &mut indexed));
            assert_eq!(
                indexed,
                game.trade_routes
                    .iter()
                    .map(|(_, route)| route_yields(&rules, game, route))
                    .fold(Yields::ZERO, |total, yields| total + yields)
            );
            indexed
        };
        let science = origin_yields(&game).science;
        let campus = game.districts.insert(District {
            city: foreign,
            kind: DistrictKind::Campus,
            ..District::default()
        });
        game.cities.get_mut(foreign).unwrap().districts.push(campus);
        assert!(origin_yields(&game).science > science);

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
        game.trade_routes.remove(repeated);
        assert_routes(&game, 100, 200);

        game.cities.get_mut(passage).unwrap().owner = owner;
        let mut indexed = Yields::ZERO;
        assert!(!index.add_yields(&rules, &game, passage, &mut indexed));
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
