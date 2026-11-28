use super::{decision::Facts, *};
use crate::model::DistrictKind;
use crate::{
    MovementPoints, geography,
    hex::HexGeometry,
    query::{self, OccupancyLayer},
    tactics,
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug)]
enum LandingRestriction {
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
                            .get_kind(&unit.kind)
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
        if district.kind != DistrictKind::Aerodrome
            || !district.building_operational(crate::model::BuildingKind::Airport)
        {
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

struct Network<'a> {
    actor: PlayerId,
    airports: BTreeMap<DistrictId, Airport>,
    facts: Facts<'a>,
}

impl<'a> Network<'a> {
    fn from_game(game: &'a Game, actor: PlayerId) -> Option<Self> {
        Self::from_facts(Facts::borrowed(game, actor, false)?)
    }

    fn from_facts(facts: Facts<'a>) -> Option<Self> {
        let Facts {
            game,
            actor,
            player,
            ..
        } = facts;
        if !player.alive
            || !player
                .civics
                .contains(&crate::research::membership::CivicId::RapidDeployment)
        {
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
            facts,
        })
    }

    fn own_unit(&self, id: UnitId) -> Option<&Unit> {
        self.facts.owned_unit(id)
    }

    fn ready(&self, rules: &Ruleset, id: UnitId) -> Option<&Unit> {
        let unit = self.own_unit(id)?;
        land_unit_ready(rules, unit).then_some(unit)
    }

    fn landing_known(&self, plot: PlotId) -> Option<&Plot> {
        let tile = self.facts.visible_tile(plot)?;
        let blocked_wonder =
            geography::natural_wonder_at(self.facts.game, plot).is_some_and(|(id, kind)| {
                self.facts.player.discovered.contains(&plot)
                    && self
                        .facts
                        .game
                        .systems
                        .geography
                        .knowledge
                        .get(&self.actor)
                        .is_some_and(|known| known.wonders.contains(&id))
                    && !geography::definition(kind).passable
            });
        (!blocked_wonder && query::is_passable_land(tile)).then_some(tile)
    }

    fn check_site(
        &self,
        rules: &Ruleset,
        id: UnitId,
        unit: &Unit,
        tile: &Plot,
    ) -> Result<(), &'static str> {
        let open = game_site_open(
            rules,
            self.facts.game,
            id,
            unit,
            tile,
            LandingCheck::Preview,
        );
        open.then_some(())
            .ok_or("airlift landing tile is protected or lacks border access")
    }

    fn occupied(&self, rules: &Ruleset, id: UnitId, plot: PlotId, layer: OccupancyLayer) -> bool {
        let game = self.facts.game;
        let facts = self.facts;

        facts.any_unit_at(rules, plot, |other, unit| {
            other != id
                && unit_blocks(
                    rules,
                    layer,
                    unit.kind.as_str(),
                    unit.embarked,
                    unit.owner == self.actor,
                )
        }) || layer != OccupancyLayer::Religious
            && query::great_person_occupants(game, |at| plot == at)
                .any(|person| person.blocks(layer, self.actor, None))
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
        self.check_site(rules, unit, mover, landing)?;
        let units = {
            let game = self.facts.game;
            &game.systems.tactics.units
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

    fn commands(&self, rules: &Ruleset, unit: UnitId) -> Vec<Command> {
        if self.airports.len() < 2 {
            return Vec::new();
        }
        let Some(mover) = self.ready(rules, unit) else {
            return Vec::new();
        };
        let departure: BTreeSet<_> = self
            .airports
            .iter()
            .filter_map(|(id, source)| source.plots.contains(&mover.plot).then_some(*id))
            .collect();
        if departure.is_empty() {
            return Vec::new();
        }
        let mut commands = Vec::new();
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
        commands
    }
}

pub(super) fn land_unit_ready(rules: &Ruleset, unit: &Unit) -> bool {
    unit.hp > 0
        && !unit.movement.is_empty()
        && unit.kind != "great_prophet"
        && rules.units.get_kind(&unit.kind).is_some_and(|def| {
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
        if !rules.districts.get(district.kind)?.defensible {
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
    Network::from_facts(facts).map_or_else(Vec::new, |network| network.commands(rules, unit))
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
    // Only members placed by this order receive the grant after activity clears their old turns.
    {
        let fortified_turns = tactics::stock_entry_fortification_turns(rules, game, plan.plot);
        for &(id, _) in &moved {
            game.units
                .get_mut(id)
                .expect("placed airlift unit")
                .fortified_turns = fortified_turns;
        }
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
