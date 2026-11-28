//! Air order admission reads only the player's disclosed facts.
use super::*;
use crate::model::DistrictKind;
use crate::visibility::{self, intelligence::PlayerEntityKnowledge};

#[derive(Clone, Copy)]
pub(super) struct Facts<'a> {
    pub(super) game: &'a Game,
    pub(super) actor: PlayerId,
    pub(super) player: &'a Player,
    sightings: Option<&'a PlayerEntityKnowledge>,
}

#[derive(Clone, Copy)]
pub(super) struct ObservedUnit<'a> {
    pub owner: PlayerId,
    pub kind: &'a UnitKind,
    pub plot: PlotId,
    pub hp: i32,
    pub embarked: bool,
    pub patrolling: bool,
}

impl<'a> ObservedUnit<'a> {
    fn live(game: &Game, id: UnitId, unit: &'a Unit) -> Self {
        Self {
            owner: unit.owner,
            kind: &unit.kind,
            plot: unit.plot,
            hp: unit.hp,
            embarked: unit.embarked,
            patrolling: game
                .systems
                .air
                .aircraft
                .get(&id)
                .is_some_and(|aircraft| aircraft.patrol.is_some()),
        }
    }

    fn sighting(unit: &'a visibility::intelligence::PublicUnit) -> Self {
        Self {
            owner: unit.owner,
            kind: &unit.kind,
            plot: unit.plot,
            hp: unit.hp,
            embarked: unit.embarked,
            patrolling: unit.patrolling,
        }
    }
}

pub(super) struct VisibleDistrict {
    pub kind: DistrictKind,
    pub plot: PlotId,
    pub construction: crate::production::ConstructionStatus,
    pub pillaged: bool,
}

impl<'a> Facts<'a> {
    pub fn borrowed(game: &'a Game, actor: PlayerId, published: bool) -> Option<Self> {
        let player = game.players.get(actor)?;
        let sightings = if published {
            game.systems.entity_knowledge.for_player(actor)
        } else {
            None
        };
        Some(Self {
            game,
            actor,
            player,
            sightings,
        })
    }

    pub fn alive(self) -> bool {
        self.player.alive
    }

    pub fn owned_unit(self, id: UnitId) -> Option<&'a Unit> {
        let Self { game, actor, .. } = self;
        game.units.get(id).filter(|u| u.owner == actor)
    }

    pub fn aircraft(self, id: UnitId) -> Option<&'a Aircraft> {
        self.game.systems.air.aircraft.get(&id)
    }

    pub fn visible_plots(self) -> &'a BTreeSet<PlotId> {
        &self.player.visible
    }

    pub fn visible_tile(self, plot: PlotId) -> Option<&'a Plot> {
        if !self.visible_plots().contains(&plot) {
            return None;
        }
        self.player.known_plots.get(&plot)
    }

    pub fn strike_tile(self, plot: PlotId) -> Option<&'a Plot> {
        if self.sightings.is_some() {
            return self.visible_tile(plot);
        }
        self.visible_plots()
            .contains(&plot)
            .then(|| self.game.board.get(plot))
            .flatten()
    }

    pub fn visible_district(self, id: DistrictId) -> Option<VisibleDistrict> {
        let district = {
            let Self {
                game,
                actor,
                sightings,
                ..
            } = self;

            let district = game.districts.get(id)?;
            if let Some(sightings) = sightings
                && !game
                    .cities
                    .get(district.city)
                    .is_some_and(|city| city.owner == actor)
            {
                let district = sightings.districts.current(id)?;
                VisibleDistrict {
                    kind: district.kind,
                    plot: district.plot,
                    construction: district.construction,
                    pillaged: district.pillaged,
                }
            } else {
                VisibleDistrict {
                    kind: district.kind,
                    plot: district.plot,
                    construction: district.construction,
                    pillaged: district.pillaged,
                }
            }
        };
        self.visible_plots()
            .contains(&district.plot)
            .then_some(district)
    }

    // Call with an owner disclosed by a visible plot or entity.
    pub fn at_war(self, owner: PlayerId) -> bool {
        let Self { game, actor, .. } = self;

        game.players.get(owner).is_some() && crate::query::at_war(game, actor, owner)
    }

    pub fn distance(self, from: PlotId, to: PlotId) -> Option<u32> {
        self.game.board.distance(from, to)
    }

    pub fn range(self, rules: &Ruleset, unit: UnitId, base_range: u32) -> u32 {
        let Self { game, .. } = self;

        crate::query::unit_stats(rules, game, unit).map_or(base_range, |stats| stats.range)
    }

    pub fn observed_unit(self, rules: &Ruleset, id: UnitId) -> Option<ObservedUnit<'a>> {
        let Self {
            game,
            actor,
            sightings,
            ..
        } = self;

        if let Some(sightings) = sightings {
            if let Some(unit) = sightings.units.current(id) {
                return self
                    .visible_plots()
                    .contains(&unit.plot)
                    .then(|| ObservedUnit::sighting(unit));
            }
            return self
                .owned_unit(id)
                .map(|unit| ObservedUnit::live(game, id, unit));
        }
        let unit = game.units.get(id)?;
        visibility::unit_visible(rules, game, actor, id).then(|| ObservedUnit::live(game, id, unit))
    }

    pub fn any_unit_at(
        self,
        rules: &Ruleset,
        plot: PlotId,
        mut predicate: impl FnMut(UnitId, ObservedUnit<'a>) -> bool,
    ) -> bool {
        match self {
            Self {
                game,
                actor,
                player,
                sightings: Some(sightings),
            } => {
                player.units.iter().any(|&id| {
                    game.units.get(id).is_some_and(|unit| {
                        unit.owner == actor
                            && unit.plot == plot
                            && predicate(id, ObservedUnit::live(game, id, unit))
                    })
                }) || player.visible.contains(&plot)
                    && sightings
                        .current_units_at(plot)
                        .any(|(id, unit)| predicate(id, ObservedUnit::sighting(unit)))
            }
            Self {
                game,
                actor,
                sightings: None,
                ..
            } => game.units.iter().any(|(id, unit)| {
                unit.plot == plot
                    && visibility::unit_visible(rules, game, actor, id)
                    && predicate(id, ObservedUnit::live(game, id, unit))
            }),
        }
    }

    pub fn visible_city(self, id: CityId) -> Option<(PlayerId, PlotId)> {
        let Self {
            game,
            actor,
            sightings,
            ..
        } = self;

        if let Some(sightings) = sightings
            && let Some(city) = sightings.cities.current(id)
        {
            return self
                .visible_plots()
                .contains(&city.plot)
                .then_some((city.owner, city.plot));
        }
        let city = game.cities.get(id)?;
        (city.owner == actor || sightings.is_none() && self.visible_plots().contains(&city.plot))
            .then_some((city.owner, city.plot))
    }

    pub fn visible_fortified_site(self, id: DistrictId) -> Option<(PlayerId, PlotId)> {
        let Self { game, .. } = self;

        let visible = self.visible_district(id)?;
        let district = game.districts.get(id)?;
        if !district
            .fortification
            .as_ref()
            .is_some_and(|fort| fort.inner_hp > 0)
        {
            return None;
        }
        Some((game.cities.get(district.city)?.owner, visible.plot))
    }

    pub fn strike_district(self, id: DistrictId) -> Option<(PlayerId, VisibleDistrict)> {
        let district = self.game.districts.get(id)?;
        let owner = self.game.cities.get(district.city)?.owner;
        let visible = self.visible_district(id)?;
        if owner != self.actor
            && let Some(sightings) = self.sightings
            && !sightings
                .districts
                .current(id)
                .is_some_and(|known| known.owner == owner && known.plot == district.plot)
        {
            return None;
        }
        Some((owner, visible))
    }

    pub fn foreign_targets(self, start: PlotId, end: PlotId) -> Vec<Target> {
        let mut targets = Vec::new();
        match self {
            Self {
                sightings: Some(sightings),
                ..
            } => {
                targets.extend(
                    sightings
                        .units
                        .current_in_plots(start, end)
                        .map(|(id, _)| Target::Unit(id)),
                );
                targets.extend(
                    sightings
                        .cities
                        .current_in_plots(start, end)
                        .map(|(id, _)| Target::City(id)),
                );
                targets.extend(
                    sightings
                        .districts
                        .current_in_plots(start, end)
                        .map(|(id, _)| Target::District(id)),
                );
                targets.sort_unstable_by_key(|target| match *target {
                    Target::Unit(id) => (0, id.0),
                    Target::City(id) => (1, id.0),
                    Target::District(id) => (2, id.0),
                    Target::Plot(id) => (3, id.0),
                });
            }
            Self {
                game,
                actor,
                player,
                sightings: None,
            } => {
                let within = |plot| (start..=end).contains(&plot) && player.visible.contains(&plot);
                targets.extend(
                    game.units
                        .iter()
                        .filter(|(_, unit)| unit.owner != actor && within(unit.plot))
                        .map(|(id, _)| Target::Unit(id)),
                );
                targets.extend(
                    game.cities
                        .iter()
                        .filter(|(_, city)| city.owner != actor && within(city.plot))
                        .map(|(id, _)| Target::City(id)),
                );
                targets.extend(
                    game.districts
                        .iter()
                        .filter(|(_, district)| {
                            within(district.plot) && district.fortification.is_some()
                        })
                        .map(|(id, _)| Target::District(id)),
                );
            }
        }
        targets
    }

    pub fn range_rows(self, from: PlotId, range: u32) -> (PlotId, PlotId) {
        let width = self.game.board.width.max(1);
        let row = from.0 / width;
        let start = row.saturating_sub(range).saturating_mul(width);
        let end = row
            .saturating_add(range)
            .saturating_mul(width)
            .saturating_add(width - 1);
        (PlotId(start), PlotId(end))
    }

    pub fn visible_within(self, from: PlotId, range: u32) -> impl Iterator<Item = PlotId> + 'a {
        let (start, end) = self.range_rows(from, range);
        self.visible_plots()
            .range(start..=end)
            .copied()
            .filter(move |&plot| {
                self.distance(from, plot)
                    .is_some_and(|distance| distance <= range)
            })
    }
}
