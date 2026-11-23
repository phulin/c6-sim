use super::{AIRFIELD_RANGE, Command, Landing, Plan, RANGE, launch_sites};
use crate::{
    air, geography,
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Plot, Unit},
    query::{self, movement, movement::observed::Facts},
    rules::{Domain, FormationClass, Ruleset, UnitClass, UnitDef},
    tactics, territory,
    visibility::{self, intelligence::PlayerEntityKnowledge},
};
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
enum View {
    Disclosed,
    Actual,
}

pub(super) struct Assessment<'a> {
    rules: &'a Ruleset,
    facts: Facts<'a>,
    sightings: Option<&'a PlayerEntityKnowledge>,
    id: UnitId,
    unit: &'a Unit,
    definition: &'a UnitDef,
}

impl<'a> Assessment<'a> {
    pub(super) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        sightings: Option<&'a PlayerEntityKnowledge>,
        id: UnitId,
    ) -> Option<Self> {
        let player = game.players.get(actor).filter(|player| player.alive)?;
        let facts = Facts {
            game,
            actor,
            player,
        };
        let unit = facts.owned_unit(id).filter(|unit| unit.hp > 0)?;
        let definition = rules.units.get_kind(&unit.kind)?;
        (definition.can_paradrop && definition.domain == Domain::Land).then_some(Self {
            rules,
            facts,
            sightings,
            id,
            unit,
            definition,
        })
    }

    fn ready(&self) -> bool {
        let Self { rules, facts, .. } = *self;
        !self.unit.movement.is_empty()
            && self.unit.movement
                >= crate::readiness::individual_allowance(rules, facts.game, self.id)
            && (!tactics::is_escorted(facts.game, self.id)
                || tactics::active_escort(rules, facts.game, self.id).is_some())
    }

    fn tile(&self, view: View, plot: PlotId) -> Option<&'a Plot> {
        match view {
            View::Disclosed => self.facts.tile(plot),
            View::Actual => self.facts.game.board.get(plot),
        }
    }

    fn launch_range(&self, view: View) -> Option<u32> {
        let facts = self.facts;
        let origin = self.tile(view, self.unit.plot)?;
        if launch_sites(facts.game.board.geometry(), self.unit.plot)
            .any(|plot| self.airfield(view, plot))
        {
            return Some(AIRFIELD_RANGE);
        }
        let territory = match view {
            View::Disclosed => {
                territory::from_visible_border(facts.game, facts.actor, facts.player, origin.owner)
            }
            View::Actual => territory::from_game(facts.game, facts.actor, origin.owner),
        };
        territory.is_friendly().then_some(RANGE)
    }

    fn airfield(&self, view: View, plot: PlotId) -> bool {
        let Self { rules, facts, .. } = *self;
        let Some(tile) = self.tile(view, plot) else {
            return false;
        };
        let district =
            tile.district.is_some_and(|id| {
                let Some(site) = facts.game.districts.get(id) else {
                    return false;
                };
                site.plot == plot
                    && site.kind != "city_center"
                    && facts.game.cities.get(site.city).is_some_and(|city| {
                        city.owner == facts.actor && city.districts.contains(&id)
                    })
                    && air::district_air_slots(facts.game, id, site) > 0
            });
        district
            || air::intact_airstrip(tile)
                && air::airstrip_owner(rules, facts.game, plot, tile) == Some(facts.actor)
                && !self.airstrip_occupation_blocked(view)
    }

    fn airstrip_occupation_blocked(&self, view: View) -> bool {
        let Self { rules, facts, .. } = *self;
        air::stock_airstrip_occupation_plot(rules, facts.game, facts.actor, |plot| {
            self.tile(view, plot)
        })
        .is_some_and(|plot| {
            self.ground_units(view, plot).any(|(owner, definition)| {
                facts.at_war(owner)
                    && definition.melee > 0
                    && !matches!(definition.class, UnitClass::Civilian | UnitClass::Support)
            })
        })
    }

    fn disclosed_range(&self) -> Option<u32> {
        if !self.ready()
            || movement::observed_formation_in_zone_of_control(
                self.rules,
                self.facts,
                self.id,
                self.sightings.is_some(),
            )
        {
            return None;
        }
        self.launch_range(View::Disclosed)
    }

    fn valid_landing(&self, view: View, to: PlotId, range: u32) -> bool {
        let Self { rules, facts, .. } = *self;
        if !facts.visible(to)
            || !facts
                .game
                .board
                .distance(self.unit.plot, to)
                .is_some_and(|distance| distance <= range)
        {
            return false;
        }
        let Some(tile) = self.tile(view, to) else {
            return false;
        };
        let passable = match view {
            View::Disclosed => facts
                .wonder(to)
                .is_none_or(|kind| geography::definition(kind).passable),
            View::Actual => geography::passable(facts.game, to),
        };
        query::is_passable_land(tile)
            && passable
            && !self.foreign_defensive_site(tile, to)
            && movement::territorial_entry_allowed(rules, facts.game, self.id, tile.owner)
    }

    fn foreign_defensive_site(&self, tile: &Plot, plot: PlotId) -> bool {
        let Self { rules, facts, .. } = *self;
        let Some(owner) = tile.owner.filter(|&owner| owner != facts.actor) else {
            return false;
        };
        let at_war = facts.at_war(owner);
        let defended = tile.city.is_some()
            || movement::defensible_district_on_tile(rules, facts.game, tile).is_some_and(
                |district| {
                    district.plot == plot
                        && (!at_war || crate::production::district_operational(district))
                },
            );
        defended && (!at_war || self.definition.ranged > self.definition.melee)
    }

    fn ground_units(
        &self,
        view: View,
        plot: PlotId,
    ) -> impl Iterator<Item = (PlayerId, &'a UnitDef)> + '_ {
        let Self { rules, facts, .. } = *self;
        facts
            .game
            .units
            .ids_at_plot_in_entry_order(plot)
            .into_iter()
            .filter_map(move |id| {
                let unit = facts.game.units.get(id)?;
                let (owner, kind, hp) = match view {
                    View::Disclosed if unit.owner != facts.actor => {
                        if let Some(sightings) = self.sightings {
                            let known = sightings
                                .units
                                .current(id)
                                .filter(|known| known.plot == plot)?;
                            (known.owner, known.kind.as_str(), known.hp)
                        } else {
                            if !visibility::unit_visible(rules, facts.game, facts.actor, id) {
                                return None;
                            }
                            (unit.owner, unit.kind.as_str(), unit.hp)
                        }
                    }
                    _ => (unit.owner, unit.kind.as_str(), unit.hp),
                };
                let definition = rules.units.get(kind)?;
                (hp > 0
                    && definition.class != UnitClass::Religious
                    && kind != "spy"
                    && !crate::trade::is_trader(kind))
                .then_some((owner, definition))
            })
    }

    fn residents(
        &self,
        view: View,
        plot: PlotId,
    ) -> impl Iterator<Item = (PlayerId, FormationClass)> + '_ {
        self.ground_units(view, plot)
            .map(|(owner, definition)| (owner, definition.formation_class()))
            .chain(
                query::great_person_occupants(self.facts.game, move |at| at == plot)
                    .map(|person| (person.owner, FormationClass::Civilian)),
            )
    }

    fn blocks_start(&self, (owner, formation): (PlayerId, FormationClass)) -> bool {
        owner != self.facts.actor || formation == self.definition.formation_class()
    }

    fn first_resident_blocks(&self, view: View, plot: PlotId) -> bool {
        self.residents(view, plot)
            .next()
            .is_some_and(|resident| self.blocks_start(resident))
    }

    fn actual_landing(&self, to: PlotId) -> Landing {
        if !self
            .launch_range(View::Actual)
            .is_some_and(|range| self.valid_landing(View::Actual, to, range))
        {
            return Landing::Unavailable;
        }
        let mut residents = self.residents(View::Actual, to);
        if residents
            .next()
            .is_some_and(|resident| self.blocks_start(resident))
        {
            return Landing::Unavailable;
        }
        // The initial permission opens the order. The placement itself also
        // checks any other foreign resident of this layer.
        if residents.any(|(owner, _)| owner != self.facts.actor) {
            Landing::PlacementRefused
        } else {
            Landing::Arrive
        }
    }

    pub(super) fn allows(&self, to: PlotId) -> bool {
        self.disclosed_range().is_some_and(|range| {
            self.valid_landing(View::Disclosed, to, range)
                && !self.first_resident_blocks(View::Disclosed, to)
        })
    }

    pub(super) fn commands(&self) -> Vec<Command> {
        let Some(range) = self.disclosed_range() else {
            return Vec::new();
        };
        let occupied: BTreeSet<_> = self
            .facts
            .game
            .units
            .iter()
            .map(|(_, unit)| unit.plot)
            .chain(
                query::great_person_occupants(self.facts.game, |_| true).map(|person| person.plot),
            )
            .collect();
        self.facts
            .player
            .visible
            .iter()
            .filter_map(|&to| {
                (self.valid_landing(View::Disclosed, to, range)
                    && (!occupied.contains(&to)
                        || !self.first_resident_blocks(View::Disclosed, to)))
                .then_some(Command::Paradrop { unit: self.id, to })
            })
            .collect()
    }
}

pub(super) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: UnitId,
    to: PlotId,
) -> Result<Plan, String> {
    let assessment = Assessment::new(rules, game, actor, None, id)
        .ok_or("Paradrop requires an owned unit with the ability")?;
    let range = assessment.disclosed_range().ok_or(
        "Paradrop requires full Movement, friendly territory or a nearby airfield, and a launch tile outside enemy Zone of Control",
    )?;
    if !assessment.valid_landing(View::Disclosed, to, range)
        || assessment.first_resident_blocks(View::Disclosed, to)
    {
        return Err("Paradrop requires a visible, accessible landing tile within range".into());
    }
    Ok(Plan {
        actor,
        unit: id,
        from: assessment.unit.plot,
        to,
        landing: assessment.actual_landing(to),
    })
}
