//! Relocation estimates use the agent owner's transport knowledge, even at commitment.
use super::*;
use crate::hex::HexGeometry;
use std::collections::VecDeque;

const ROAD_REACH: u32 = 14;
const SEA_REACH: u32 = 24;
const LAKE_LIMIT: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum TravelMode {
    Air,
    Road,
    Sea,
    Foot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TravelQuote {
    pub mode: TravelMode,
    pub transport_turns: u32,
    pub establishment_turns: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journey {
    pub mode: TravelMode,
    pub arrival_turn: u32,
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

    fn destination_disclosed(&self, city: KnownCity) -> bool {
        city.owner.is_none_or(|owner| {
            owner == self.actor
                || (self.player.met.contains(&owner) && allowed_host(self.game, self.actor, owner))
        })
    }

    fn known_destination(&self, city: CityId) -> Option<KnownCity> {
        self.known_city(city)
            .filter(|&target| self.destination_disclosed(target))
    }

    pub(super) fn destination_ids(&self) -> impl Iterator<Item = CityId> + '_ {
        self.cities()
            .into_iter()
            .filter_map(|(city, target)| self.destination_disclosed(target).then_some(city))
    }

    pub(super) fn can_target(&self, city: CityId) -> bool {
        self.known_destination(city).is_some()
    }

    pub(super) fn quote_for(
        &self,
        unit: &Unit,
        spy: Option<&Spy>,
        city: CityId,
    ) -> Option<TravelQuote> {
        let target = self.known_destination(city)?;
        let (plot, origin) = self.origin(unit, spy);
        let foreign_establishment = if target.owner == Some(self.actor) {
            0
        } else {
            establishment(self.game, self.actor, spy)
        };
        Some(self.quote(
            &self.routes(plot, origin),
            &self.endpoint(target.plot, Some(city)),
            foreign_establishment,
        ))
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
                                && d.kind == "aerodrome"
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
        }
    }
}

pub(super) fn idle(spy: Option<&Spy>) -> bool {
    spy.is_none_or(|s| matches!(s.status, MissionState::Home | MissionState::Ready { .. }))
}

fn destination_allowed(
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
    if !allowed_host(game, actor, city.owner) {
        return Err("spy cannot deploy to this host");
    }
    Ok(())
}

pub(super) fn legal_destinations(
    game: &Game,
    actor: PlayerId,
    spy: UnitId,
) -> impl Iterator<Item = Command> {
    let available = game
        .players
        .get(actor)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        && idle(game.systems.espionage.spies.get(&spy));
    game.cities.iter().filter_map(move |(city, target)| {
        (available && destination_allowed(game, actor, city, target).is_ok())
            .then_some(Command::Travel { spy, city })
    })
}

fn establishment(game: &Game, actor: PlayerId, spy: Option<&Spy>) -> u32 {
    if spy.is_some_and(|s| s.promotions.contains(&Promotion::Disguise)) {
        0
    } else {
        crate::environment::spy_establishment_turns(game, actor, 2)
    }
}

pub(super) fn prepare(
    game: &Game,
    actor: PlayerId,
    spy: UnitId,
    agent: Option<&Spy>,
    city: CityId,
) -> Result<Plan, String> {
    let target = game.cities.get(city).ok_or("known city required")?;
    destination_allowed(game, actor, city, target)?;
    if !idle(agent) {
        return Err("spy is busy".into());
    }
    let map = Map::new(game, actor).unwrap();
    let (plot, origin) = map.origin(game.units.get(spy).unwrap(), agent);
    let routes = map.routes(plot, origin);
    let foreign_establishment = if target.owner == actor {
        0
    } else {
        establishment(game, actor, agent)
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
        journey: Journey {
            mode: quote.mode,
            arrival_turn,
        },
        due: arrival_turn.saturating_add(quote.establishment_turns),
    })
}

pub(super) fn observe(
    game: &Game,
    actor: PlayerId,
) -> BTreeMap<UnitId, BTreeMap<CityId, TravelQuote>> {
    let Some(map) =
        Map::new(game, actor).filter(|m| m.player.alive && m.player.kind == PlayerKind::Major)
    else {
        return BTreeMap::new();
    };
    let mut agents = game
        .units
        .iter()
        .filter_map(|(id, unit)| {
            let spy = game.systems.espionage.spies.get(&id);
            (unit.owner == actor && unit.kind == "spy" && idle(spy)).then_some((id, unit, spy))
        })
        .peekable();
    if agents.peek().is_none() {
        return BTreeMap::new();
    }
    let destinations: Vec<_> = map
        .cities()
        .into_iter()
        .filter(|(_, c)| map.destination_disclosed(*c))
        .map(|(id, c)| (id, c.owner != Some(actor), map.endpoint(c.plot, Some(id))))
        .collect();
    let mut origins = BTreeMap::new();
    agents
        .map(|(id, unit, spy)| {
            let (plot, city) = map.origin(unit, spy);
            let routes = origins
                .entry((plot, city))
                .or_insert_with(|| map.routes(plot, city));
            let foreign_establishment = establishment(game, actor, spy);
            let quotes = destinations
                .iter()
                .map(|(city, foreign, destination)| {
                    let base = if *foreign { foreign_establishment } else { 0 };
                    (*city, map.quote(routes, destination, base))
                })
                .collect();
            (id, quotes)
        })
        .collect()
}
