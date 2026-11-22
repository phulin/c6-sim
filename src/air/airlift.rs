use super::{decision::Facts, *};
use crate::{
    MovementPoints, geography,
    hex::HexGeometry,
    query::{self, OccupancyLayer},
    tactics,
    visibility::Observation,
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
                            .get(unit.kind.as_str())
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
    Game(&'a Game, Facts<'a>),
    Observation(&'a Observation),
}

struct Network<'a> {
    actor: PlayerId,
    airports: BTreeMap<DistrictId, Airport>,
    view: View<'a>,
}

impl<'a> Network<'a> {
    fn from_game(game: &'a Game, actor: PlayerId) -> Option<Self> {
        Self::from_facts(Facts::borrowed(game, actor, false)?)
    }

    fn from_facts(facts: Facts<'a>) -> Option<Self> {
        let Facts::Borrowed {
            game,
            actor,
            player,
            ..
        } = facts
        else {
            return None;
        };
        if !player.alive || !player.civics.contains("rapid_deployment") {
            return None;
        }
        let geometry = game.board.geometry();
        Some(Self {
            actor,
            airports: player
                .cities
                .iter()
                .filter_map(|&id| {
                    game.cities
                        .get(id)
                        .filter(|city| city.owner == actor)
                        .map(|city| (id, city))
                })
                .flat_map(|(city_id, city)| {
                    city.districts.iter().filter_map(move |&id| {
                        let district = game
                            .districts
                            .get(id)
                            .filter(|district| district.city == city_id)?;
                        Airport::operational(district, city.plot, geometry)
                            .map(|airport| (id, airport))
                    })
                })
                .collect(),
            view: View::Game(game, facts),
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

    fn own_unit(&self, id: UnitId) -> Option<&Unit> {
        match self.view {
            View::Game(game, _) => game.units.get(id),
            View::Observation(o) => o
                .units
                .iter()
                .find(|(other, _)| *other == id)?
                .1
                .owned
                .as_deref(),
        }
        .filter(|unit| unit.owner == self.actor)
    }

    fn ready(&self, rules: &Ruleset, id: UnitId) -> Option<&Unit> {
        let unit = self.own_unit(id)?;
        land_unit_ready(rules, unit).then_some(unit)
    }

    fn landing_known(&self, plot: PlotId) -> Option<&Plot> {
        let (visible, known, blocked_wonder) = match self.view {
            View::Game(game, _) => {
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
            View::Game(game, _) => {
                game_site_open(rules, game, id, unit, tile, LandingCheck::Preview)
            }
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

    fn occupied(&self, rules: &Ruleset, id: UnitId, plot: PlotId, layer: OccupancyLayer) -> bool {
        match self.view {
            View::Game(game, facts) => {
                facts.any_unit_at(rules, plot, |other, unit| {
                    other != id
                        && unit_blocks(
                            rules,
                            layer,
                            unit.kind,
                            unit.embarked,
                            unit.owner == self.actor,
                        )
                }) || layer != OccupancyLayer::Religious
                    && query::great_person_occupants(game, |at| plot == at)
                        .any(|person| person.blocks(layer, self.actor, None))
            }
            View::Observation(o) => {
                o.units.iter().any(|(other, unit)| {
                    *other != id
                        && unit.plot == plot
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
    ) -> Result<Vec<UnitId>, &'static str> {
        let mover = self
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
            View::Game(game, _) => &game.systems.tactics.units,
            View::Observation(o) => {
                &o.domains
                    .tactics
                    .as_ref()
                    .ok_or("airlift requires escort facts")?
                    .units
            }
        };
        let members: Vec<_> = if let Some(group) = tactics::escort_group_from(units, unit)? {
            group.ordered_members().collect()
        } else {
            vec![unit]
        };
        for &id in &members {
            let member = self
                .own_unit(id)
                .ok_or("airlift requires a valid escort formation")?;
            let layer = OccupancyLayer::for_unit(rules, &member.kind, false)
                .ok_or("airlift requires a valid escort formation")?;
            if self.occupied(rules, id, plot, layer) {
                return Err("airlift landing tile is occupied");
            }
        }
        Ok(members)
    }

    fn commands(&self, rules: &Ruleset, units: impl IntoIterator<Item = UnitId>) -> Vec<Command> {
        if self.airports.len() < 2 {
            return Vec::new();
        }
        let mut commands = Vec::new();
        for unit in units {
            let Some(mover) = self.ready(rules, unit) else {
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

pub(super) fn land_unit_ready(rules: &Ruleset, unit: &Unit) -> bool {
    unit.hp > 0
        && !unit.movement.is_empty()
        && unit.kind != "great_prophet"
        && rules.units.get(unit.kind.as_str()).is_some_and(|def| {
            def.domain == Domain::Land
                && !def.can_trade
                && crate::unit_orders::has_route_domain(rules, unit)
        })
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
        if !rules.districts.get(district.kind.as_str())?.defensible {
            return None;
        }
        (
            district.city,
            crate::production::district_operational(district),
        )
    };
    let city = game.cities.get(city)?;
    let owner = city.owner;
    if owner == actor {
        return None;
    }
    if crate::systems::is_at_war(game, actor, owner) {
        return operational.then_some(LandingRestriction::DefendedAtWar);
    }
    // Peacetime placement uses the district's historical base strength at any damage level.
    (tactics::historical_district_base_strength(game, city) > 0)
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
    mover: UnitId,
    plot: PlotId,
    layer: OccupancyLayer,
) -> bool {
    game.units.iter().any(|(id, unit)| {
        id != mover
            && unit.plot == plot
            && unit_blocks(rules, layer, &unit.kind, unit.embarked, unit.owner == actor)
    }) || layer != OccupancyLayer::Religious
        && query::great_person_occupants(game, |person_plot| person_plot == plot)
            .any(|person| person.blocks(layer, actor, None))
}

/// Single-use airlift payload prepared against the current game.
pub(crate) struct Plan {
    actor: PlayerId,
    plot: PlotId,
    unit: UnitId,
    members: Vec<UnitId>,
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    airport: DistrictId,
    plot: PlotId,
) -> Result<Plan, String> {
    let members = Network::from_game(game, actor)
        .ok_or("airlift requires Rapid Deployment")?
        .assess(rules, unit, airport, plot)?;

    Ok(Plan {
        actor,
        plot,
        unit,
        members,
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

pub(super) fn allows(
    rules: &Ruleset,
    facts: Facts<'_>,
    unit: UnitId,
    airport: DistrictId,
    plot: PlotId,
) -> bool {
    if !facts
        .owned_unit(unit)
        .is_some_and(|unit| land_unit_ready(rules, unit))
    {
        return false;
    }
    Network::from_facts(facts)
        .is_some_and(|network| network.assess(rules, unit, airport, plot).is_ok())
}

pub(super) fn for_unit(rules: &Ruleset, facts: Facts<'_>, unit: UnitId) -> Vec<Command> {
    if !facts
        .owned_unit(unit)
        .is_some_and(|unit| land_unit_ready(rules, unit))
    {
        return Vec::new();
    }
    Network::from_facts(facts).map_or_else(Vec::new, |network| {
        network.commands(rules, std::iter::once(unit))
    })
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

fn execution_landing_open(rules: &Ruleset, game: &Game, plan: &Plan, id: UnitId) -> bool {
    let Some(tile) = game.board.get(plan.plot) else {
        return false;
    };
    let Some(unit) = game.units.get(id) else {
        return false;
    };
    let embarked = crate::bridges::embarked_after(rules, game, unit, plan.plot);
    let Some(layer) = OccupancyLayer::for_unit(rules, &unit.kind, embarked) else {
        return false;
    };
    // Placement has stricter rules than the preview and includes concealed units.
    query::is_passable_land(tile)
        && geography::passable(game, plan.plot)
        && query::movement_capabilities(rules, game, id).is_some_and(|capabilities| {
            let passage = capabilities.domain == Domain::Sea
                && crate::canals::naval_passage(rules, game, plan.plot);
            query::terrain_entry_allowed_with_passage(&capabilities, tile, passage)
        })
        && game_site_open(rules, game, id, unit, tile, LandingCheck::Execution)
        && !game_occupied(rules, game, plan.actor, id, plan.plot, layer)
}

pub(crate) fn apply_prepared(rules: &Ruleset, game: &mut Game, plan: Plan) -> Vec<String> {
    let mut moved = Vec::new();
    let mut placed = 0;
    for &id in &plan.members {
        let from = game.units.get(id).expect("prepared airlift unit").plot;
        if from != plan.plot {
            if !execution_landing_open(rules, game, &plan, id) {
                break;
            }
            tactics::move_escort(rules, game, id, plan.plot, MovementPoints::ZERO);
            moved.push((id, from));
        }
        placed += 1;
    }
    for &id in &plan.members {
        let unit = game.units.get_mut(id).expect("prepared airlift unit");
        unit.mark_activity();
        unit.movement = MovementPoints::ZERO;
    }
    if moved.is_empty() && placed != plan.members.len() {
        return vec!["Airlift aborted: landing tile unavailable".into()];
    }

    let mut events = Vec::new();
    for (id, from) in moved {
        events.extend(tactics::on_unit_enter_without_capture(rules, game, id));
        geography::unit_moved(rules, game, id);
        let to = game.units.get(id).map_or(plan.plot, |unit| unit.plot);
        crate::engine::emit_game_event(
            game,
            crate::engine::GameEvent::UnitMoved {
                actor: plan.actor,
                unit: id,
                from,
                to,
            },
        );
    }
    crate::religion::on_unit_moved(rules, game);
    if placed == plan.members.len() {
        events.push(format!("Unit {} airlifted to {}", plan.unit.0, plan.plot.0));
    } else {
        events.push("Airlift stopped: landing tile unavailable".into());
    }
    events
}
