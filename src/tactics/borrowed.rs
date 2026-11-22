//! Tactical orders derived from an owned unit and its disclosed surroundings.
use super::*;
use crate::{
    action_space::Family,
    trade::{self, RouteDomain, TradeRoute},
    visibility::{self, intelligence::PlayerEntityKnowledge},
};

pub(crate) struct Orders<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    sightings: Option<&'a PlayerEntityKnowledge>,
}

#[derive(Default)]
pub(crate) struct UnitOptions {
    pub(crate) known: Vec<Command>,
    pub(crate) before_capture: Vec<Command>,
    pub(crate) after_capture: Vec<Command>,
}

impl UnitOptions {
    pub(crate) fn families(self) -> Vec<Family> {
        let Self {
            known,
            mut before_capture,
            after_capture,
        } = self;
        before_capture.extend(after_capture);
        [(known, true), (before_capture, false)]
            .into_iter()
            .filter(|(commands, _)| !commands.is_empty())
            .map(|(commands, known)| observation::family(commands, known, Vec::new()))
            .collect()
    }
}

impl<'a> Orders<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
        published: bool,
    ) -> Self {
        Self {
            rules,
            game,
            actor,
            player,
            sightings: published
                .then(|| game.systems.entity_knowledge.for_player(actor))
                .flatten(),
        }
    }

    pub(crate) fn options(&self, id: UnitId) -> UnitOptions {
        let mut options = UnitOptions::default();
        let Some(unit) = self.ready(id) else {
            return options;
        };
        self.infrastructure(id, unit, &mut options);
        let coastal = crate::civilization::complete::can_coastal_raid(self.rules, self.game, id);
        let adjacent = if coastal {
            self.game.board.neighbors(unit.plot)
        } else {
            Vec::new()
        };
        for &plot in &adjacent {
            self.coastal(id, plot, &mut options);
        }
        if trade::can_plunder_with(self.rules, self.actor, unit)
            && std::iter::once(unit.plot)
                .chain(adjacent.iter().copied())
                .any(|plot| {
                    self.visible(plot)
                        && self.contacts(plot).any(|(_, unit)| {
                            trade::is_trader(unit.kind) && self.contact_at_war(unit.owner)
                        })
                })
        {
            options.after_capture.extend(
                self.game
                    .trade_routes
                    .iter()
                    .filter(|(_, route)| self.plunder_reaches(unit, &adjacent, route))
                    .map(|(route, _)| Command::PlunderTradeRoute { unit: id, route }),
            );
        }
        options
    }

    pub(crate) fn allows(&self, order: &Command) -> Option<bool> {
        Some(match *order {
            Command::Pillage { unit, .. } | Command::Repair { unit, .. } => {
                self.ready(unit).is_some_and(|state| {
                    let mut options = UnitOptions::default();
                    self.infrastructure(unit, state, &mut options);
                    options.known.contains(order) || options.before_capture.contains(order)
                })
            }
            Command::CoastalRaid { unit, plot, .. } => self.ready(unit).is_some_and(|state| {
                if self.game.board.distance(state.plot, plot) != Some(1)
                    || !crate::civilization::complete::can_coastal_raid(self.rules, self.game, unit)
                {
                    return false;
                }
                let mut options = UnitOptions::default();
                self.coastal(unit, plot, &mut options);
                options.known.contains(order) || options.after_capture.contains(order)
            }),
            Command::PlunderTradeRoute { unit, route } => self.ready(unit).is_some_and(|state| {
                trade::can_plunder_with(self.rules, self.actor, state)
                    && self.game.trade_routes.get(route).is_some_and(|route| {
                        let adjacent = if crate::civilization::complete::can_coastal_raid(
                            self.rules, self.game, unit,
                        ) {
                            self.game.board.neighbors(state.plot)
                        } else {
                            Vec::new()
                        };
                        self.plunder_reaches(state, &adjacent, route)
                    })
            }),
            _ => return None,
        })
    }

    fn ready(&self, id: UnitId) -> Option<&'a Unit> {
        self.game.units.get(id).filter(|unit| {
            unit.owner == self.actor
                && unit.hp > 0
                && !unit.movement.is_empty()
                && self.rules.units.contains_key(unit.kind.as_str())
        })
    }

    fn visible(&self, plot: PlotId) -> bool {
        self.player.visible.contains(&plot)
    }

    fn contact_at_war(&self, owner: PlayerId) -> bool {
        self.game.players.contains(owner) && crate::query::at_war(self.game, self.actor, owner)
    }

    fn disclosed_war(&self, owner: PlayerId) -> bool {
        self.contact_at_war(owner)
            && (self.player.met.contains(&owner)
                || self.player.visible.iter().any(|plot| {
                    self.player
                        .known_plots
                        .get(plot)
                        .is_some_and(|tile| tile.owner == Some(owner))
                })
                || self
                    .game
                    .cities
                    .iter()
                    .any(|(_, city)| city.owner == owner && self.visible(city.plot))
                || crate::query::great_person_occupants(self.game, |plot| self.visible(plot))
                    .any(|person| person.owner == owner)
                || if let Some(sightings) = self.sightings {
                    sightings
                        .units
                        .current_entries()
                        .any(|(_, unit)| unit.owner == owner && self.visible(unit.plot))
                } else {
                    self.game.units.iter().any(|(id, unit)| {
                        unit.owner == owner
                            && visibility::unit_visible(self.rules, self.game, self.actor, id)
                    })
                })
    }

    fn tile_hostile(&self, plot: PlotId, tile: &Plot) -> bool {
        pillage::hostile_tile(tile, |owner| {
            if self.visible(plot) {
                self.contact_at_war(owner)
            } else {
                self.disclosed_war(owner)
            }
        })
    }

    fn contacts(&self, plot: PlotId) -> impl Iterator<Item = (UnitId, Contact<'a>)> + '_ {
        self.sightings
            .into_iter()
            .flat_map(move |sightings| sightings.current_units_at(plot))
            .map(|(id, unit)| {
                (
                    id,
                    Contact {
                        owner: unit.owner,
                        kind: &unit.kind,
                        embarked: unit.embarked,
                    },
                )
            })
            .chain(
                self.sightings
                    .is_none()
                    .then(|| self.game.units.iter())
                    .into_iter()
                    .flatten()
                    .filter(move |&(id, unit)| {
                        unit.plot == plot
                            && visibility::unit_visible(self.rules, self.game, self.actor, id)
                    })
                    .map(|(id, unit)| {
                        (
                            id,
                            Contact {
                                owner: unit.owner,
                                kind: &unit.kind,
                                embarked: unit.embarked,
                            },
                        )
                    }),
            )
    }

    fn infrastructure(&self, id: UnitId, unit: &Unit, options: &mut UnitOptions) {
        let Some(tile) = self.player.known_plots.get(&unit.plot) else {
            return;
        };
        if unit.charges > 0
            && crate::engine::workers::capabilities(self.rules, unit).repair
            && (tile.owner == Some(self.actor) || pillage::neutral_engineer_infrastructure(tile))
        {
            let drought =
                self.visible(unit.plot) && crate::environment::drought_at(self.game, unit.plot);
            if crate::engine::workers::improvement_repair_available(tile, drought) {
                options.known.push(Command::Repair {
                    unit: id,
                    target: PillageTarget::Improvement,
                });
            }
            if tile.owner == Some(self.actor) && tile.route_is_pillaged() {
                options.known.push(Command::Repair {
                    unit: id,
                    target: PillageTarget::Route,
                });
            }
        }
        if !pillage::direct_pillager(self.rules, unit) {
            return;
        }
        if tile.operational_route().exists() {
            options.before_capture.push(Command::Pillage {
                unit: id,
                target: PillageTarget::Route,
            });
        }
        let hostile = self.tile_hostile(unit.plot, tile);
        if (hostile || pillage::neutral_engineer_infrastructure(tile))
            && pillage::improvement_target_allowed(self.rules, tile)
        {
            options.before_capture.push(Command::Pillage {
                unit: id,
                target: PillageTarget::Improvement,
            });
        }
        if hostile {
            options.known.extend(
                self.district_targets(unit.plot, tile)
                    .into_iter()
                    .map(|target| Command::Pillage { unit: id, target }),
            );
        }
    }

    fn coastal(&self, id: UnitId, plot: PlotId, options: &mut UnitOptions) {
        let Some(tile) = self
            .player
            .known_plots
            .get(&plot)
            .filter(|t| self.visible(plot) && coastal::land_target(t))
        else {
            return;
        };
        let raid = |target| Command::CoastalRaid {
            unit: id,
            plot,
            target,
        };
        if self.player.kind != PlayerKind::Barbarian && self.game.world.camps.contains_key(&plot) {
            options.after_capture.push(raid(PillageTarget::Outpost));
        }
        if self.player.kind == PlayerKind::Major && self.game.systems.npc.villages.contains(&plot) {
            options
                .after_capture
                .push(raid(PillageTarget::TribalVillage));
        }
        if self.tile_hostile(plot, tile) {
            if pillage::improvement_target_allowed(self.rules, tile) {
                options.after_capture.push(raid(PillageTarget::Improvement));
            }
            if self.game.board.get(plot).is_some_and(coastal::land_target) {
                options
                    .known
                    .extend(self.district_targets(plot, tile).into_iter().map(raid));
            }
        }
        options
            .after_capture
            .extend(self.contacts(plot).filter_map(|(target, unit)| {
                (self.contact_at_war(unit.owner) && capturable_civilian_kind(self.rules, unit.kind))
                    .then(|| raid(PillageTarget::Civilian(target)))
            }));
    }

    fn district_targets(&self, plot: PlotId, tile: &Plot) -> Vec<PillageTarget> {
        let Some(id) = tile.district.filter(|_| self.visible(plot)) else {
            return Vec::new();
        };
        let Some(district) = self.game.districts.get(id).filter(|d| d.plot == plot) else {
            return Vec::new();
        };
        // The visible plot and the ready local pillager are the disclosure grant.
        let Some((_, buildings)) =
            pillage::pillage_buildings_on(self.rules, self.game, self.actor, plot)
                .filter(|(actual, _)| *actual == id)
        else {
            return Vec::new();
        };
        if self.contacts(plot).any(|(_, unit)| {
            self.contact_at_war(unit.owner) && military_kind(self.rules, unit.kind)
        }) {
            return Vec::new();
        }
        std::iter::once(PillageTarget::District)
            .chain(buildings.unpillaged().cloned().map(PillageTarget::Building))
            .filter(|target| {
                pillage::district_target_allowed(
                    self.rules,
                    &district.kind,
                    district.construction,
                    district.pillaged,
                    buildings.unpillaged().map(String::as_str),
                    target,
                )
            })
            .collect()
    }

    fn plunder_reaches(&self, unit: &Unit, adjacent: &[PlotId], route: &TradeRoute) -> bool {
        let (plot, contact) = if let Some(sightings) = self.sightings {
            let Some(trader) = sightings.units.current(route.trader) else {
                return false;
            };
            (
                trader.plot,
                Contact {
                    owner: trader.owner,
                    kind: &trader.kind,
                    embarked: trader.embarked,
                },
            )
        } else {
            let Some(trader) = self.game.units.get(route.trader).filter(|trader| {
                (trader.plot == unit.plot || adjacent.contains(&trader.plot))
                    && self.visible(trader.plot)
                    && visibility::unit_visible(self.rules, self.game, self.actor, route.trader)
            }) else {
                return false;
            };
            (
                trader.plot,
                Contact {
                    owner: trader.owner,
                    kind: &trader.kind,
                    embarked: trader.embarked,
                },
            )
        };
        let coastal = adjacent.contains(&plot);
        if !self.visible(plot) || unit.plot != plot && !coastal {
            return false;
        }
        if !(if contact.owner == route.owner {
            self.contact_at_war(route.owner)
        } else {
            self.disclosed_war(route.owner)
        }) {
            return false;
        }
        let deck = crate::bridges::disclosed_deck(
            self.rules,
            self.player.known_plots.get(&plot),
            self.game.world.wonder_sites.get(&plot),
        );
        trade::plunder_reaches(
            self.rules,
            unit,
            plot,
            RouteDomain::from_sea(contact.embarked),
            deck,
            coastal,
        )
    }
}

struct Contact<'a> {
    owner: PlayerId,
    kind: &'a str,
    embarked: bool,
}
