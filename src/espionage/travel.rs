//! Relocation forecasts and committed Spy journeys.
use super::*;
use crate::hex::HexGeometry;
use crate::model::DistrictKind;
use std::collections::VecDeque;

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

pub(super) struct Map<'a> {
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
}

impl<'a> Map<'a> {
    pub(super) fn new(game: &'a Game, actor: PlayerId) -> Option<Self> {
        let player = game.players.get(actor)?;
        Some(Self {
            game,
            actor,
            player,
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
        _unit: &Unit,
        spy: Option<&Spy>,
        city: CityId,
    ) -> Option<TravelQuote> {
        let target = self.known_destination(rules, city)?;
        {
            return Some(self.stock_quote(spy, city, target));
        }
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
}

pub(super) fn idle(spy: Option<&Spy>) -> bool {
    spy.is_none_or(|s| matches!(s.status, MissionState::Home | MissionState::Ready { .. }))
}

pub(super) fn deployment_readiness(
    _rules: &Ruleset,
    unit: &Unit,
    spy: Option<&Spy>,
) -> Result<(), &'static str> {
    if !idle(spy) {
        return Err("spy is busy");
    }
    if unit.movement.is_empty() {
        return Err("spy needs remaining movement to deploy");
    }
    Ok(())
}

fn allowed_destination_host(
    _rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    host: PlayerId,
) -> bool {
    if actor != host {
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
    {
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
}
