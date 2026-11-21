use super::*;
use crate::{
    MovementPoints, geography,
    hex::HexGeometry,
    query, tactics, trade,
    visibility::{self, Observation},
};
use std::collections::BTreeSet;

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

    fn ready(&self, rules: &Ruleset, id: UnitId) -> Option<(&Unit, UnitClass)> {
        let unit = match self.view {
            View::Game(game) => {
                if tactics::unit_pending(game, id) || trade::is_active_trader(game, id) {
                    return None;
                }
                game.units.get(id)?
            }
            View::Observation(o) => {
                let tactics = o.domains.tactics.as_ref()?;
                if tactics.liberation.contains_key(&id)
                    || o.domains
                        .trade
                        .as_ref()?
                        .routes
                        .iter()
                        .any(|r| r.trader == id)
                {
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
            && unit.kind != "spy"
            && def.domain == Domain::Land)
            .then_some((unit, def.class))
    }

    fn landing_known(&self, plot: PlotId) -> bool {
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
        visible.contains(&plot)
            && !blocked_wonder
            && known
                .get(&plot)
                .is_some_and(|tile| landing_terrain(tile, self.actor))
    }

    fn occupied(&self, rules: &Ruleset, plot: PlotId, class: UnitClass) -> bool {
        match self.view {
            View::Game(game) => game.units.iter().any(|(id, unit)| {
                unit.plot == plot
                    && blocks(
                        rules,
                        class,
                        &unit.kind,
                        unit.embarked,
                        unit.owner == self.actor,
                        trade::is_active_trader(game, id),
                    )
                    && visibility::unit_visible(rules, game, self.actor, id)
            }),
            View::Observation(o) => o.units.iter().any(|(id, unit)| {
                unit.plot == plot
                    && blocks(
                        rules,
                        class,
                        &unit.kind,
                        unit.embarked,
                        unit.owner == self.actor,
                        o.domains
                            .trade
                            .as_ref()
                            .is_some_and(|trade| trade.routes.iter().any(|r| r.trader == *id)),
                    )
            }),
        }
    }

    fn assess(
        &self,
        rules: &Ruleset,
        unit: UnitId,
        airport: DistrictId,
        plot: PlotId,
    ) -> Result<Assessment, &'static str> {
        let (mover, class) = self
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
        if mover.plot == plot || !destination.plots.contains(&plot) || !self.landing_known(plot) {
            return Err(
                "airlift requires a visible, passable landing tile at or next to the destination Aerodrome or City Center",
            );
        }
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
            class,
            companions: Vec::new(),
        };
        if let Some(group) = tactics::escort_group_from(units, unit)? {
            for peer in group.members().filter(|&peer| peer != unit) {
                let (_, peer_class) = self
                    .ready(rules, peer)
                    .filter(|(other, _)| other.plot == mover.plot)
                    .ok_or("airlift requires all escort members to be ready land units")?;
                plan.companions.push((peer, peer_class));
            }
        }
        if plan
            .members()
            .any(|(_, class)| self.occupied(rules, plot, class))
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
    class: UnitClass,
    companions: Vec<(UnitId, UnitClass)>,
}

impl Assessment {
    fn members(&self) -> impl Iterator<Item = (UnitId, UnitClass)> {
        std::iter::once((self.unit, self.class)).chain(self.companions.iter().copied())
    }
}

fn landing_terrain(tile: &Plot, actor: PlayerId) -> bool {
    query::is_passable_land(tile) && tile.owner.is_none_or(|owner| owner == actor)
}

fn blocks(
    rules: &Ruleset,
    mover: UnitClass,
    kind: &str,
    embarked: bool,
    same_owner: bool,
    active_trader: bool,
) -> bool {
    // Based aircraft occupy dedicated air slots rather than a land stacking layer.
    let other = query::OccupancyLayer::for_unit(rules, kind, embarked);
    other != Some(query::OccupancyLayer::Air)
        && query::occupancy_blocks(
            query::OccupancyLayer::new(Domain::Land, mover, false),
            other,
            same_owner,
            active_trader,
            kind == "spy",
        )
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

    // A concealed obstruction affects the result of a committed order only.
    let blocked = !game.board.get(plot).is_some_and(|tile| {
        landing_terrain(tile, actor)
            && geography::passable(game, plot)
            && tile
                .city
                .and_then(|id| game.cities.get(id))
                .is_none_or(|city| city.owner == actor)
    }) || assessment.members().any(|(_, class)| {
        game.units.iter().any(|(id, unit)| {
            unit.plot == plot
                && blocks(
                    rules,
                    class,
                    &unit.kind,
                    unit.embarked,
                    unit.owner == actor,
                    trade::is_active_trader(game, id),
                )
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
