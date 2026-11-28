//! Relocation forecasts and committed Spy journeys.
use super::*;
use crate::hex::HexGeometry;
use crate::model::DistrictKind;
use std::collections::VecDeque;

const ROAD_REACH: u32 = 14;
const SEA_REACH: u32 = 24;
const LAKE_LIMIT: usize = 9;
const CITY_CENTER_TRANSPORT: (u32, TravelMode) = (4, TravelMode::CityCenter);
const NO_DISTRICT_TRANSPORT: (u32, TravelMode) = (100, TravelMode::Unspecified);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum TravelMode {
    Air,
    Road,
    Sea,
    Foot,
    CityCenter,
    CommercialHub,
    Harbor,
    Aerodrome,
    Unspecified,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TravelQuoteCertainty {
    /// The forecast uses only disclosed facts. The committed timing can differ.
    #[default]
    Estimate,
    /// The disclosed facts determine the timing if the city remains selectable.
    Exact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TravelQuote {
    /// The destination district family supplying the stock transport time, or the
    /// transport method for an authored ruleset.
    pub mode: TravelMode,
    pub transport_turns: u32,
    pub establishment_turns: u32,
    #[serde(default)]
    pub certainty: TravelQuoteCertainty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Journey {
    /// A single off-map timer settled at the owner's next eligible opening.
    StockDeployment,
    /// The intermediate arrival checkpoint saved by authored and older journeys.
    #[serde(untagged)]
    WithArrival { mode: TravelMode, arrival_turn: u32 },
}

#[derive(Clone, Copy)]
struct KnownCity {
    plot: PlotId,
    owner: Option<PlayerId>,
}

struct Endpoint {
    plot: PlotId,
    air: bool,
    water: Vec<PlotId>,
}

struct Routes {
    origin: Endpoint,
    roads: BTreeMap<PlotId, u32>,
    sea: BTreeMap<PlotId, u32>,
}

pub(super) struct Map<'a> {
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    geometry: HexGeometry,
}

impl<'a> Map<'a> {
    pub(super) fn new(game: &'a Game, actor: PlayerId) -> Option<Self> {
        let player = game.players.get(actor)?;
        Some(Self {
            game,
            actor,
            player,
            geometry: game.board.geometry(),
        })
    }

    fn tile(&self, plot: PlotId) -> Option<&Plot> {
        self.game
            .board
            .get(plot)
            .filter(|tile| self.player.visible.contains(&plot) || tile.owner == Some(self.actor))
            .or_else(|| self.player.known_plots.get(&plot))
    }

    fn current_city_known(&self, city: &City) -> bool {
        city.owner == self.actor || self.player.visible.contains(&city.plot)
    }

    fn cities(&self) -> BTreeMap<CityId, KnownCity> {
        let mut cities: BTreeMap<_, _> = self
            .player
            .known_plots
            .iter()
            .filter(|(plot, _)| !self.player.visible.contains(plot))
            .filter_map(|(&plot, tile)| {
                Some((
                    tile.city?,
                    KnownCity {
                        plot,
                        owner: tile.owner,
                    },
                ))
            })
            .collect();
        cities.extend(
            self.game
                .cities
                .iter()
                .filter(|(_, city)| self.current_city_known(city))
                .map(|(id, c)| {
                    (
                        id,
                        KnownCity {
                            plot: c.plot,
                            owner: Some(c.owner),
                        },
                    )
                }),
        );
        cities
    }

    fn current_city(&self, id: CityId) -> Option<KnownCity> {
        let city = self
            .game
            .cities
            .get(id)
            .filter(|c| self.current_city_known(c))?;
        Some(KnownCity {
            plot: city.plot,
            owner: Some(city.owner),
        })
    }

    fn remembered_city(&self, id: CityId, include_visible: bool) -> Option<KnownCity> {
        let at = |plot, tile: &Plot| {
            (tile.city == Some(id) && (include_visible || !self.player.visible.contains(&plot)))
                .then_some(KnownCity {
                    plot,
                    owner: tile.owner,
                })
        };
        let sighting = self
            .game
            .systems
            .entity_knowledge
            .for_player(self.actor)
            .and_then(|knowledge| knowledge.cities.last_seen(id));
        // A saved map may predate entity sightings. Plot memory remains the
        // source for a previously seen city and its last observed owner.
        sighting
            .and_then(|city| at(city.plot, self.player.known_plots.get(&city.plot)?))
            .or_else(|| {
                self.player
                    .known_plots
                    .iter()
                    .rev()
                    .find_map(|(&plot, tile)| at(plot, tile))
            })
    }

    fn known_city(&self, id: CityId) -> Option<KnownCity> {
        self.current_city(id)
            .or_else(|| self.remembered_city(id, false))
    }

    pub(super) fn observed_host(&self, id: CityId) -> Option<PlayerId> {
        self.current_city(id)
            .or_else(|| self.remembered_city(id, true))
            .and_then(|city| city.owner)
    }

    fn destination_disclosed(&self, rules: &Ruleset, city: KnownCity) -> bool {
        city.owner.is_none_or(|owner| {
            owner == self.actor
                || (self.player.met.contains(&owner)
                    && allowed_destination_host(rules, self.game, self.actor, owner))
        })
    }

    fn known_destination(&self, rules: &Ruleset, city: CityId) -> Option<KnownCity> {
        self.known_city(city)
            .filter(|&target| self.destination_disclosed(rules, target))
    }

    pub(super) fn destination_ids<'b>(
        &'b self,
        rules: &'b Ruleset,
    ) -> impl Iterator<Item = CityId> + 'b {
        self.cities()
            .into_iter()
            .filter_map(|(city, target)| self.destination_disclosed(rules, target).then_some(city))
    }

    pub(super) fn can_target(&self, rules: &Ruleset, city: CityId) -> bool {
        self.known_destination(rules, city).is_some()
    }

    pub(super) fn quote_for(
        &self,
        rules: &Ruleset,
        unit: &Unit,
        spy: Option<&Spy>,
        city: CityId,
    ) -> Option<TravelQuote> {
        let target = self.known_destination(rules, city)?;
        if stock(rules) {
            return Some(self.stock_quote(spy, city, target));
        }
        let (plot, origin) = self.origin(unit, spy);
        let foreign_establishment = if target.owner == Some(self.actor) {
            0
        } else {
            establishment(self.game, self.actor, spy, 2)
        };
        Some(self.quote(
            &self.routes(plot, origin),
            &self.endpoint(target.plot, Some(city)),
            foreign_establishment,
        ))
    }

    fn stock_quote(&self, spy: Option<&Spy>, city: CityId, target: KnownCity) -> TravelQuote {
        let own_city = target.owner == Some(self.actor);
        let transport = self
            .game
            .cities
            .get(city)
            .and_then(|city| {
                stock_transport(self.game, city, |district| {
                    own_city || self.player.visible.contains(&district.plot)
                })
            })
            // The destination is a known city, so it has a City Center even
            // when its other districts are outside the actor's sight.
            .unwrap_or_else(|| {
                if own_city {
                    NO_DISTRICT_TRANSPORT
                } else {
                    CITY_CENTER_TRANSPORT
                }
            });
        let certainty = if own_city || transport.1 == TravelMode::Aerodrome {
            TravelQuoteCertainty::Exact
        } else {
            TravelQuoteCertainty::Estimate
        };
        let (transport_turns, establishment_turns) =
            stock_turns(self.game, self.actor, spy, own_city, transport.0);
        TravelQuote {
            mode: transport.1,
            transport_turns,
            establishment_turns,
            certainty,
        }
    }

    fn origin(&self, unit: &Unit, spy: Option<&Spy>) -> (PlotId, Option<CityId>) {
        if let Some(MissionState::Ready { city, .. }) = spy.map(|s| &s.status)
            && let Some(known) = self.known_city(*city)
        {
            return (known.plot, Some(*city));
        }
        let training_city = self.game.board.get(unit.plot).and_then(|tile| tile.city);
        for city in training_city.into_iter().chain(self.player.capital) {
            if let Some(c) = self.game.cities.get(city).filter(|c| c.owner == self.actor) {
                return (c.plot, Some(city));
            }
        }
        (unit.plot, None)
    }

    fn endpoint(&self, plot: PlotId, city: Option<CityId>) -> Endpoint {
        let air = city.is_some_and(|city| {
            self.game.cities.get(city).is_some_and(|c| {
                c.plot == plot
                    && c.districts.iter().any(|&id| {
                        self.game.districts.get(id).is_some_and(|d| {
                            d.city == city
                                && (c.owner == self.actor || self.player.visible.contains(&d.plot))
                                && d.kind == DistrictKind::Aerodrome
                                && crate::production::district_operational(d)
                        })
                    })
            })
        });
        Endpoint {
            plot,
            air,
            water: self
                .geometry
                .neighbors(plot)
                .into_iter()
                .filter(|&p| self.tile(p).is_some_and(crate::query::is_navigable_water))
                .collect(),
        }
    }

    // Require known ocean access or enough mapped water to distinguish it from a lake.
    fn open_water(&self, start: PlotId) -> bool {
        let mut seen = BTreeSet::new();
        let mut pending = vec![start];
        while let Some(plot) = pending.pop() {
            match self
                .tile(plot)
                .filter(|t| crate::query::is_navigable_water(t))
                .map(|t| t.terrain)
            {
                Some(Terrain::Ocean) => return true,
                Some(Terrain::Coast) if seen.insert(plot) => {
                    if seen.len() > LAKE_LIMIT {
                        return true;
                    }
                    pending.extend(self.geometry.neighbors(plot));
                }
                _ => {}
            }
        }
        false
    }

    fn reachable(
        &self,
        starts: impl IntoIterator<Item = PlotId>,
        reach: u32,
        traversable: impl Fn(&Plot) -> bool,
    ) -> BTreeMap<PlotId, u32> {
        let mut distances = BTreeMap::new();
        let mut queue = VecDeque::new();
        for plot in starts {
            distances.insert(plot, 0);
            queue.push_back((plot, 0));
        }
        while let Some((from, steps)) = queue.pop_front() {
            if steps == reach {
                continue;
            }
            for to in self.geometry.neighbors(from) {
                if let std::collections::btree_map::Entry::Vacant(entry) = distances.entry(to)
                    && self.tile(to).is_some_and(&traversable)
                {
                    entry.insert(steps + 1);
                    queue.push_back((to, steps + 1));
                }
            }
        }
        distances
    }

    fn routes(&self, plot: PlotId, city: Option<CityId>) -> Routes {
        let origin = self.endpoint(plot, city);
        // City Centers serve as junctions. All other links need known intact roads.
        let roads = self.reachable(city.map(|_| plot), ROAD_REACH, |tile| {
            tile.city.is_some() || tile.operational_route().exists()
        });
        let sea = self.reachable(
            origin.water.iter().copied().filter(|&p| self.open_water(p)),
            SEA_REACH - 2,
            crate::query::is_navigable_water,
        );
        Routes { origin, roads, sea }
    }

    fn quote(
        &self,
        routes: &Routes,
        destination: &Endpoint,
        foreign_establishment: u32,
    ) -> TravelQuote {
        let origin = &routes.origin;
        let distance = self
            .geometry
            .distance(origin.plot, destination.plot)
            .unwrap_or(1);
        let foot = distance.div_ceil(6).clamp(1, 5);
        let road = routes
            .roads
            .get(&destination.plot)
            .map(|n| n.div_ceil(10).max(1));
        let sea = destination
            .water
            .iter()
            .filter_map(|tile| routes.sea.get(tile))
            .min()
            .map(|steps| (steps + 2).div_ceil(12));
        let air = (origin.air && destination.air).then_some(1);
        let (base, mode) = if distance == 0 {
            (1, TravelMode::Foot)
        } else {
            [
                air.map(|n| (n, TravelMode::Air)),
                road.map(|n| (n, TravelMode::Road)),
                sea.map(|n| (n, TravelMode::Sea)),
                Some((foot, TravelMode::Foot)),
            ]
            .into_iter()
            .flatten()
            .min()
            .unwrap()
        };
        let speed = crate::environment::speed_percent(self.game);
        let transport_turns = duration(base, speed);
        let ready_turns = duration(base + foreign_establishment, speed);
        TravelQuote {
            mode,
            transport_turns,
            establishment_turns: ready_turns - transport_turns,
            certainty: TravelQuoteCertainty::Estimate,
        }
    }
}

pub(super) fn idle(spy: Option<&Spy>) -> bool {
    spy.is_none_or(|s| matches!(s.status, MissionState::Home | MissionState::Ready { .. }))
}

pub(super) fn deployment_readiness(
    rules: &Ruleset,
    unit: &Unit,
    spy: Option<&Spy>,
) -> Result<(), &'static str> {
    if !idle(spy) {
        return Err("spy is busy");
    }
    if stock(rules) && unit.movement.is_empty() {
        return Err("spy needs remaining movement to deploy");
    }
    Ok(())
}

fn allowed_destination_host(rules: &Ruleset, game: &Game, actor: PlayerId, host: PlayerId) -> bool {
    if stock(rules) && actor != host {
        let team = game.players.get(actor).and_then(|p| p.team);
        if team.is_some() && team == game.players.get(host).and_then(|p| p.team) {
            return false;
        }
    }
    allowed_host(game, actor, host)
}

fn destination_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: CityId,
    city: &City,
) -> Result<(), &'static str> {
    let known = city.owner == actor
        || game.players.get(actor).is_some_and(|p| {
            p.met.contains(&city.owner)
                && (p.visible.contains(&city.plot)
                    || p.known_plots
                        .get(&city.plot)
                        .is_some_and(|tile| tile.city == Some(id)))
        });
    if !known {
        return Err("known city required");
    }
    if !allowed_destination_host(rules, game, actor, city.owner) {
        return Err("spy cannot deploy to this host");
    }
    Ok(())
}

fn establishment(game: &Game, actor: PlayerId, spy: Option<&Spy>, base: u32) -> u32 {
    if spy.is_some_and(|s| s.promotions.contains(&Promotion::Disguise)) {
        0
    } else {
        crate::environment::spy_establishment_turns(game, actor, base)
    }
}

pub(super) fn stock(rules: &Ruleset) -> bool {
    rules.id == crate::content::STOCK_RULESET_ID
}

fn stock_transport(
    game: &Game,
    city: &City,
    disclosed: impl Fn(&District) -> bool,
) -> Option<(u32, TravelMode)> {
    city.districts
        .iter()
        .filter_map(|&id| game.districts.get(id))
        .filter(|district| disclosed(district) && crate::production::district_completed(district))
        .filter_map(|district| {
            Some(match district.kind {
                DistrictKind::Aerodrome => (1, TravelMode::Aerodrome),
                DistrictKind::Harbor | DistrictKind::RoyalNavyDockyard | DistrictKind::Cothon => {
                    (2, TravelMode::Harbor)
                }
                DistrictKind::CommercialHub | DistrictKind::Suguba => {
                    (3, TravelMode::CommercialHub)
                }
                DistrictKind::CityCenter => CITY_CENTER_TRANSPORT,
                _ => return None,
            })
        })
        .min()
}

fn stock_turns(
    game: &Game,
    actor: PlayerId,
    spy: Option<&Spy>,
    own_city: bool,
    travel: u32,
) -> (u32, u32) {
    let establish = if own_city {
        0
    } else {
        establishment(game, actor, spy, 3)
    };
    let speed = crate::environment::speed_percent(game);
    let scale = |turns| (u64::from(turns) * u64::from(speed) / 100).min(u64::from(u32::MAX)) as u32;
    (scale(travel), scale(establish))
}

pub(super) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    spy: UnitId,
    agent: Option<&Spy>,
    city: CityId,
) -> Result<Plan, String> {
    let target = game.cities.get(city).ok_or("known city required")?;
    destination_allowed(rules, game, actor, city, target)?;
    let unit = game.units.get(spy).unwrap();
    deployment_readiness(rules, unit, agent)?;
    if stock(rules) {
        let (transport, _) =
            stock_transport(game, target, |_| true).unwrap_or(NO_DISTRICT_TRANSPORT);
        let (travel, establishment) =
            stock_turns(game, actor, agent, target.owner == actor, transport);
        return Ok(Plan::Travel {
            spy,
            city,
            owner: target.owner,
            journey: Journey::StockDeployment,
            due: game
                .turn
                .saturating_add(travel)
                .saturating_add(establishment),
        });
    }
    let map = Map::new(game, actor).unwrap();
    let (plot, origin) = map.origin(unit, agent);
    let routes = map.routes(plot, origin);
    let foreign_establishment = if target.owner == actor {
        0
    } else {
        establishment(game, actor, agent, 2)
    };
    let quote = map.quote(
        &routes,
        &map.endpoint(target.plot, Some(city)),
        foreign_establishment,
    );
    let arrival_turn = game.turn.saturating_add(quote.transport_turns);
    Ok(Plan::Travel {
        spy,
        city,
        owner: target.owner,
        journey: Journey::WithArrival {
            mode: quote.mode,
            arrival_turn,
        },
        due: arrival_turn.saturating_add(quote.establishment_turns),
    })
}
