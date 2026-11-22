use super::*;
use crate::{
    MovementPoints, geography,
    hex::HexGeometry,
    query::{self, OccupancyLayer},
    tactics,
    visibility::{self, Observation},
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum LandingRestriction {
    DefendedAtPeace,
    DefendedAtWar,
}

#[derive(Clone, Copy)]
enum LandingCheck {
    Preview,
    Execution,
}

impl LandingRestriction {
    fn allows(self, rules: &Ruleset, unit: &Unit, check: LandingCheck) -> bool {
        match self {
            Self::DefendedAtPeace => false,
            Self::DefendedAtWar => {
                !tactics::military_kind(rules, &unit.kind)
                    || matches!(check, LandingCheck::Preview)
                        && rules
                            .units
                            .get(&unit.kind)
                            .is_some_and(|def| def.ranged <= def.melee && def.bombard <= def.melee)
            }
        }
    }
}

struct Airport {
    plots: Vec<PlotId>,
}

impl Airport {
    fn operational(district: &District, city: PlotId, geometry: HexGeometry) -> Option<Self> {
        if district.kind != "aerodrome" || !district.building_operational("airport") {
            return None;
        }

        let mut plots = Vec::with_capacity(14);
        for center in [district.plot, city] {
            if geometry.hex(center).is_none() {
                continue;
            }
            for plot in std::iter::once(center).chain(geometry.neighbors(center)) {
                if !plots.contains(&plot) {
                    plots.push(plot);
                }
            }
        }
        Some(Self { plots })
    }
}

enum View<'a> {
    Game(&'a Game),
    Observation(&'a Observation),
}

struct Network<'a> {
    actor: PlayerId,
    airports: BTreeMap<DistrictId, Airport>,
    view: View<'a>,
}

impl<'a> Network<'a> {
    fn from_game(game: &'a Game, actor: PlayerId) -> Option<Self> {
        let player = game.players.get(actor)?;
        if !player.alive || !player.civics.contains("rapid_deployment") {
            return None;
        }
        let geometry = game.board.geometry();
        Some(Self {
            actor,
            airports: game
                .districts
                .iter()
                .filter_map(|(id, d)| {
                    let city = game.cities.get(d.city).filter(|c| c.owner == actor)?;
                    Airport::operational(d, city.plot, geometry).map(|airport| (id, airport))
                })
                .collect(),
            view: View::Game(game),
        })
    }

    fn from_observation(o: &'a Observation) -> Option<Self> {
        if !o.player.alive || !o.player.civics.contains("rapid_deployment") {
            return None;
        }
        let geometry = HexGeometry::new(o.width, o.height, o.wrap_x)?;
        Some(Self {
            actor: o.player_id,
            airports: o
                .owned_districts
                .iter()
                .filter_map(|(id, d)| {
                    let (_, city) = o
                        .cities
                        .iter()
                        .find(|(city_id, city)| *city_id == d.city && city.owner == o.player_id)?;
                    Airport::operational(d, city.plot, geometry).map(|airport| (*id, airport))
                })
                .collect(),
            view: View::Observation(o),
        })
    }

    fn ready(&self, rules: &Ruleset, id: UnitId) -> Option<(&Unit, OccupancyLayer)> {
        let unit = match self.view {
            View::Game(game) => {
                if tactics::unit_pending(game, id) {
                    return None;
                }
                game.units.get(id)?
            }
            View::Observation(o) => {
                let tactics = o.domains.tactics.as_ref()?;
                if tactics.liberation.contains_key(&id) {
                    return None;
                }
                o.units
                    .iter()
                    .find(|(other, _)| *other == id)?
                    .1
                    .owned
                    .as_ref()?
            }
        };
        let def = rules.units.get(&unit.kind)?;
        let origin = match self.view {
            View::Game(game) => game.players.get(self.actor)?.known_plots.get(&unit.plot),
            View::Observation(o) => o.known_tiles.get(&unit.plot),
        };
        (origin.is_some_and(query::is_passable_land)
            && unit.owner == self.actor
            && unit.hp > 0
            && !unit.movement.is_empty()
            && !unit.embarked
            && unit.kind != "great_prophet"
            && !def.can_trade
            && crate::unit_orders::has_route_domain(rules, unit)
            && def.domain == Domain::Land)
            .then_some((unit, OccupancyLayer::new(Domain::Land, def.class, false)))
    }

    fn landing_known(&self, plot: PlotId) -> Option<&Plot> {
        let (visible, known, blocked_wonder) = match self.view {
            View::Game(game) => {
                let player = game.players.get(self.actor).expect("known airlift actor");
                let blocked_wonder =
                    geography::natural_wonder_at(game, plot).is_some_and(|(id, kind)| {
                        player.discovered.contains(&plot)
                            && game
                                .systems
                                .geography
                                .knowledge
                                .get(&self.actor)
                                .is_some_and(|known| known.wonders.contains(&id))
                            && !geography::definition(kind).passable
                    });
                (&player.visible, &player.known_plots, blocked_wonder)
            }
            View::Observation(o) => {
                let blocked_wonder = o.geography.wonders.values().any(|wonder| {
                    wonder.tiles.contains(&plot) && !geography::definition(wonder.kind).passable
                });
                (&o.visible, &o.known_tiles, blocked_wonder)
            }
        };
        if !visible.contains(&plot) || blocked_wonder {
            return None;
        }
        known
            .get(&plot)
            .filter(|tile| query::is_passable_land(tile))
    }

    fn check_site(
        &self,
        rules: &Ruleset,
        id: UnitId,
        unit: &Unit,
        plot: PlotId,
        tile: &Plot,
    ) -> Result<(), &'static str> {
        let open = match self.view {
            View::Game(game) => game_site_open(rules, game, id, unit, tile, LandingCheck::Preview),
            View::Observation(o) => {
                query::movement::observed_territorial_entry_allowed(rules, o, id, unit, tile.owner)
                    && o.domains
                        .airlift_landing_restrictions
                        .get(&plot)
                        .is_none_or(|restriction| {
                            restriction.allows(rules, unit, LandingCheck::Preview)
                        })
            }
        };
        open.then_some(())
            .ok_or("airlift landing tile is protected or lacks border access")
    }

    fn occupied(&self, rules: &Ruleset, plot: PlotId, layer: OccupancyLayer) -> bool {
        match self.view {
            View::Game(game) => game_occupied(rules, game, self.actor, plot, layer, true),
            View::Observation(o) => {
                o.units.iter().any(|(_, unit)| {
                    unit.plot == plot
                        && unit_blocks(
                            rules,
                            layer,
                            &unit.kind,
                            unit.embarked,
                            unit.owner == self.actor,
                        )
                }) || layer != OccupancyLayer::Religious
                    && o.great_person_occupants
                        .iter()
                        .any(|person| person.plot == plot && person.blocks(layer, self.actor, None))
            }
        }
    }

    fn assess(
        &self,
        rules: &Ruleset,
        unit: UnitId,
        airport: DistrictId,
        plot: PlotId,
    ) -> Result<Assessment, &'static str> {
        let (mover, layer) = self
            .ready(rules, unit)
            .ok_or("airlift requires a ready land unit")?;
        let destination = self
            .airports
            .get(&airport)
            .ok_or("airlift requires an owned, operational destination Airport")?;
        if !self
            .airports
            .iter()
            .any(|(id, source)| *id != airport && source.plots.contains(&mover.plot))
        {
            return Err("airlift requires a different owned, operational Airport near departure");
        }
        let landing = self
            .landing_known(plot)
            .filter(|_| mover.plot != plot && destination.plots.contains(&plot))
            .ok_or(
                "airlift requires a visible, passable landing tile at or next to the destination Aerodrome or City Center",
            )?;
        self.check_site(rules, unit, mover, plot, landing)?;
        let units = match self.view {
            View::Game(game) => &game.systems.tactics.units,
            View::Observation(o) => {
                &o.domains
                    .tactics
                    .as_ref()
                    .ok_or("airlift requires escort facts")?
                    .units
            }
        };
        let mut plan = Assessment {
            from: mover.plot,
            unit,
            layer,
            companions: Vec::new(),
        };
        if let Some(group) = tactics::escort_group_from(units, unit)? {
            for peer in group.members().filter(|&peer| peer != unit) {
                let (member, peer_layer) = self
                    .ready(rules, peer)
                    .filter(|(other, _)| other.plot == mover.plot)
                    .ok_or("airlift requires all escort members to be ready land units")?;
                self.check_site(rules, peer, member, plot, landing)?;
                plan.companions.push((peer, peer_layer));
            }
        }
        if plan
            .members()
            .any(|(_, layer)| self.occupied(rules, plot, layer))
        {
            return Err("airlift landing tile is occupied");
        }
        Ok(plan)
    }

    fn commands(&self, rules: &Ruleset, units: impl IntoIterator<Item = UnitId>) -> Vec<Command> {
        if self.airports.len() < 2 {
            return Vec::new();
        }
        let mut commands = Vec::new();
        for unit in units {
            let Some((mover, _)) = self.ready(rules, unit) else {
                continue;
            };
            let departure: BTreeSet<_> = self
                .airports
                .iter()
                .filter_map(|(id, source)| source.plots.contains(&mover.plot).then_some(*id))
                .collect();
            if departure.is_empty() {
                continue;
            }
            for (&airport, destination) in &self.airports {
                if departure.len() == 1 && departure.contains(&airport) {
                    continue;
                }
                for &plot in &destination.plots {
                    if self.assess(rules, unit, airport, plot).is_ok() {
                        commands.push(Command::Airlift {
                            unit,
                            airport,
                            plot,
                        });
                    }
                }
            }
        }
        commands
    }
}

struct Assessment {
    from: PlotId,
    unit: UnitId,
    layer: OccupancyLayer,
    companions: Vec<(UnitId, OccupancyLayer)>,
}

impl Assessment {
    fn members(&self) -> impl Iterator<Item = (UnitId, OccupancyLayer)> {
        std::iter::once((self.unit, self.layer)).chain(self.companions.iter().copied())
    }
}

fn game_site_open(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    tile: &Plot,
    check: LandingCheck,
) -> bool {
    query::movement::territorial_entry_allowed(rules, game, id, tile.owner)
        && landing_restriction(rules, game, unit.owner, tile)
            .is_none_or(|restriction| restriction.allows(rules, unit, check))
}

fn landing_restriction(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    tile: &Plot,
) -> Option<LandingRestriction> {
    let (city, operational) = if let Some(city) = tile.city {
        (city, true)
    } else {
        let district = game.districts.get(tile.district?)?;
        if !rules.districts.get(&district.kind)?.defensible {
            return None;
        }
        (
            district.city,
            crate::production::district_operational(district),
        )
    };
    let owner = game.cities.get(city)?.owner;
    if owner == actor {
        return None;
    }
    if crate::systems::is_at_war(game, actor, owner) {
        return operational.then_some(LandingRestriction::DefendedAtWar);
    }
    // The peacetime placement check uses militia strength, regardless of damage.
    (tactics::empire_melee_baseline(rules, game, owner) > 10)
        .then_some(LandingRestriction::DefendedAtPeace)
}

pub(crate) fn observe_restrictions(
    rules: &Ruleset,
    game: &Game,
    observation: &Observation,
) -> BTreeMap<PlotId, LandingRestriction> {
    let Some(network) = Network::from_observation(observation).filter(|n| n.airports.len() >= 2)
    else {
        return BTreeMap::new();
    };
    let candidates: BTreeSet<_> = network
        .airports
        .values()
        .flat_map(|airport| {
            airport
                .plots
                .iter()
                .copied()
                .filter(|plot| observation.visible.contains(plot))
        })
        .collect();
    candidates
        .into_iter()
        .filter_map(|plot| {
            let tile = observation.known_tiles.get(&plot)?;
            landing_restriction(rules, game, observation.player_id, tile)
                .map(|restriction| (plot, restriction))
        })
        .collect()
}

fn unit_blocks(
    rules: &Ruleset,
    mover: OccupancyLayer,
    kind: &str,
    embarked: bool,
    same_owner: bool,
) -> bool {
    // Religious units occupy a different location layer from other landings.
    let other = OccupancyLayer::for_unit(rules, kind, embarked);
    (mover == OccupancyLayer::Religious) == (other == Some(OccupancyLayer::Religious))
        && query::occupancy_blocks(mover, other, same_owner, kind == "spy")
}

fn game_occupied(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
    layer: OccupancyLayer,
    known_only: bool,
) -> bool {
    game.units.iter().any(|(id, unit)| {
        unit.plot == plot
            && unit_blocks(rules, layer, &unit.kind, unit.embarked, unit.owner == actor)
            && (!known_only || visibility::unit_visible(rules, game, actor, id))
    }) || layer != OccupancyLayer::Religious
        && query::great_person_occupants(game, |person_plot| {
            person_plot == plot
                && (!known_only
                    || game
                        .players
                        .get(actor)
                        .is_some_and(|p| p.visible.contains(&plot)))
        })
        .any(|person| person.blocks(layer, actor, None))
}

/// Single-use airlift payload prepared against the current game.
pub(crate) struct Plan {
    actor: PlayerId,
    from: PlotId,
    plot: PlotId,
    unit: UnitId,
    companions: Vec<UnitId>,
    blocked: bool,
}

impl Plan {
    fn members(&self) -> impl Iterator<Item = UnitId> {
        std::iter::once(self.unit).chain(self.companions.iter().copied())
    }
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    airport: DistrictId,
    plot: PlotId,
) -> Result<Plan, String> {
    let assessment = Network::from_game(game, actor)
        .ok_or("airlift requires Rapid Deployment")?
        .assess(rules, unit, airport, plot)?;

    // The relocation check applies stricter defense rules and sees concealed occupants.
    let blocked = !game.board.get(plot).is_some_and(|tile| {
        query::is_passable_land(tile)
            && geography::passable(game, plot)
            && assessment.members().all(|(id, layer)| {
                game.units.get(id).is_some_and(|unit| {
                    game_site_open(rules, game, id, unit, tile, LandingCheck::Execution)
                }) && !game_occupied(rules, game, actor, plot, layer, false)
            })
    });
    Ok(Plan {
        actor,
        from: assessment.from,
        plot,
        unit,
        companions: assessment
            .companions
            .into_iter()
            .map(|(id, _)| id)
            .collect(),
        blocked,
    })
}

pub(super) fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    airport: DistrictId,
    plot: PlotId,
) -> Result<(), String> {
    prepare(rules, game, actor, unit, airport, plot).map(|_| ())
}

pub(super) fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    Network::from_game(game, actor).map_or_else(Vec::new, |network| {
        network.commands(
            rules,
            game.players.get(actor).unwrap().units.iter().copied(),
        )
    })
}

pub(super) fn action_options(rules: &Ruleset, o: &Observation) -> Vec<Command> {
    Network::from_observation(o).map_or_else(Vec::new, |network| {
        network.commands(
            rules,
            o.units
                .iter()
                .filter_map(|(id, u)| u.owned.as_ref().map(|_| *id)),
        )
    })
}

pub(crate) fn apply_prepared(rules: &Ruleset, game: &mut Game, plan: Plan) -> Vec<String> {
    if plan.blocked {
        for id in plan.members() {
            game.units.get_mut(id).unwrap().mark_activity();
            game.units
                .get_mut(id)
                .expect("prepared airlift unit")
                .movement = MovementPoints::ZERO;
        }
        return vec!["Airlift aborted: landing tile unavailable".into()];
    }

    for id in plan.members() {
        tactics::move_escort(rules, game, id, plan.plot, MovementPoints::ZERO);
    }
    let mut events = Vec::new();
    for id in plan.members() {
        events.extend(tactics::on_unit_enter(rules, game, id));
        geography::unit_moved(rules, game, id);
        let to = game.units.get(id).map_or(plan.plot, |unit| unit.plot);
        crate::engine::emit_game_event(
            game,
            crate::engine::GameEvent::UnitMoved {
                actor: plan.actor,
                unit: id,
                from: plan.from,
                to,
            },
        );
    }
    crate::religion::on_unit_moved(rules, game);
    events.push(format!("Unit {} airlifted to {}", plan.unit.0, plan.plot.0));
    events
}
