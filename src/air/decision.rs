//! Air order admission reads only the player's disclosed facts.
use super::*;
use crate::visibility::{self, Observation, intelligence::PlayerEntityKnowledge};

#[derive(Clone, Copy)]
pub(super) enum Facts<'a> {
    Snapshot(&'a Observation),
    Borrowed {
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
        sightings: Option<&'a PlayerEntityKnowledge>,
    },
}

#[derive(Clone, Copy)]
pub(super) struct ObservedUnit<'a> {
    pub kind: &'a str,
}

pub(super) struct VisibleDistrict<'a> {
    pub kind: &'a str,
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
        Some(Self::Borrowed {
            game,
            actor,
            player,
            sightings,
        })
    }

    pub fn alive(self) -> bool {
        match self {
            Self::Snapshot(o) => o.player.alive,
            Self::Borrowed { player, .. } => player.alive,
        }
    }

    pub fn owned_unit(self, id: UnitId) -> Option<&'a Unit> {
        match self {
            Self::Snapshot(o) => o
                .units
                .binary_search_by_key(&id, |(other, _)| *other)
                .ok()
                .and_then(|index| o.units[index].1.owned.as_deref())
                .filter(|unit| unit.owner == o.player_id),
            Self::Borrowed { game, actor, .. } => game.units.get(id).filter(|u| u.owner == actor),
        }
    }

    pub fn aircraft(self, id: UnitId) -> Option<&'a Aircraft> {
        match self {
            Self::Snapshot(o) => o.air.aircraft.get(&id),
            Self::Borrowed { game, .. } => game.systems.air.aircraft.get(&id),
        }
    }

    pub fn visible_plots(self) -> &'a BTreeSet<PlotId> {
        match self {
            Self::Snapshot(o) => &o.visible,
            Self::Borrowed { player, .. } => &player.visible,
        }
    }

    pub fn visible_tile(self, plot: PlotId) -> Option<&'a Plot> {
        if !self.visible_plots().contains(&plot) {
            return None;
        }
        match self {
            Self::Snapshot(o) => o.known_tiles.get(&plot),
            Self::Borrowed { player, .. } => player.known_plots.get(&plot),
        }
    }

    pub fn visible_district(self, id: DistrictId) -> Option<VisibleDistrict<'a>> {
        let district = match self {
            Self::Snapshot(o) => {
                let district = o.domains.tactics.as_ref()?.visible_districts.get(&id)?;
                VisibleDistrict {
                    kind: &district.kind,
                    plot: district.plot,
                    construction: district.construction,
                    pillaged: district.pillaged,
                }
            }
            Self::Borrowed {
                game,
                actor,
                sightings,
                ..
            } => {
                let district = game.districts.get(id)?;
                if let Some(sightings) = sightings
                    && !game
                        .cities
                        .get(district.city)
                        .is_some_and(|city| city.owner == actor)
                {
                    let district = sightings.districts.current(id)?;
                    VisibleDistrict {
                        kind: &district.kind,
                        plot: district.plot,
                        construction: district.construction,
                        pillaged: district.pillaged,
                    }
                } else {
                    VisibleDistrict {
                        kind: &district.kind,
                        plot: district.plot,
                        construction: district.construction,
                        pillaged: district.pillaged,
                    }
                }
            }
        };
        self.visible_plots()
            .contains(&district.plot)
            .then_some(district)
    }

    pub fn at_war(self, owner: PlayerId) -> bool {
        match self {
            Self::Snapshot(o) => o.known_players.get(&owner).is_some_and(|p| p.at_war),
            Self::Borrowed { game, actor, .. } => {
                game.players.get(owner).is_some() && crate::query::at_war(game, actor, owner)
            }
        }
    }

    pub fn distance(self, from: PlotId, to: PlotId) -> Option<u32> {
        match self {
            Self::Snapshot(o) => crate::action_space::distance(o, from, to),
            Self::Borrowed { game, .. } => game.board.distance(from, to),
        }
    }

    pub fn range(self, rules: &Ruleset, unit: UnitId, base_range: u32) -> u32 {
        match self {
            Self::Snapshot(o) => o
                .owned_unit_stats
                .get(&unit)
                .map_or(base_range, |stats| stats.range),
            Self::Borrowed { game, .. } => {
                crate::query::unit_stats(rules, game, unit).map_or(base_range, |stats| stats.range)
            }
        }
    }

    pub fn any_unit_at(
        self,
        rules: &Ruleset,
        plot: PlotId,
        mut predicate: impl FnMut(ObservedUnit<'a>) -> bool,
    ) -> bool {
        match self {
            Self::Snapshot(o) => o
                .units
                .iter()
                .any(|(_, unit)| unit.plot == plot && predicate(ObservedUnit { kind: &unit.kind })),
            Self::Borrowed {
                game,
                actor,
                player,
                sightings: Some(sightings),
            } => {
                player.units.iter().any(|&id| {
                    game.units.get(id).is_some_and(|unit| {
                        unit.owner == actor
                            && unit.plot == plot
                            && predicate(ObservedUnit { kind: &unit.kind })
                    })
                }) || sightings
                    .current_units_at(plot)
                    .any(|(_, unit)| predicate(ObservedUnit { kind: &unit.kind }))
            }
            Self::Borrowed {
                game,
                actor,
                sightings: None,
                ..
            } => game.units.iter().any(|(id, unit)| {
                unit.plot == plot
                    && predicate(ObservedUnit { kind: &unit.kind })
                    && visibility::unit_visible(rules, game, actor, id)
            }),
        }
    }
}
