use super::{Command, is_escorted, military, move_escort, on_unit_enter};
use crate::{
    MovementPoints, air,
    geography::{self, definition},
    hex::HexGeometry,
    ids::*,
    model::{Game, Player, Plot, Unit},
    query::{self, GreatPersonOccupant, OccupancyLayer, movement},
    rules::{Domain, Ruleset},
    territory,
    visibility::{self, Observation, intelligence::PlayerEntityKnowledge},
};
use std::collections::BTreeSet;

const RANGE: u32 = 7;
const AIRFIELD_RANGE: u32 = 12;

#[derive(Clone, Copy)]
enum View<'a> {
    KnownGame {
        game: &'a Game,
        player: &'a Player,
    },
    Observation(&'a Observation),
    Borrowed {
        game: &'a Game,
        player: &'a Player,
        sightings: Option<&'a PlayerEntityKnowledge>,
    },
}

struct Assessment<'a> {
    rules: &'a Ruleset,
    actor: PlayerId,
    geometry: HexGeometry,
    view: View<'a>,
}

impl<'a> Assessment<'a> {
    fn game(rules: &'a Ruleset, game: &'a Game, actor: PlayerId) -> Option<Self> {
        let player = game.players.get(actor)?;
        player.alive.then_some(Self {
            rules,
            actor,
            geometry: game.board.geometry(),
            view: View::KnownGame { game, player },
        })
    }

    fn observed(rules: &'a Ruleset, o: &'a Observation) -> Option<Self> {
        Some(Self {
            rules,
            actor: o.player_id,
            geometry: HexGeometry::new(o.width, o.height, o.wrap_x)?,
            view: View::Observation(o),
        })
    }

    fn borrowed(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
        sightings: Option<&'a PlayerEntityKnowledge>,
    ) -> Self {
        Self {
            rules,
            actor,
            geometry: game.board.geometry(),
            view: View::Borrowed {
                game,
                player,
                sightings,
            },
        }
    }

    fn visible(&self) -> &BTreeSet<PlotId> {
        match self.view {
            View::KnownGame { player, .. } | View::Borrowed { player, .. } => &player.visible,
            View::Observation(o) => &o.visible,
        }
    }

    fn tile(&self, plot: PlotId) -> Option<&Plot> {
        if !self.visible().contains(&plot) {
            return None;
        }
        match self.view {
            View::KnownGame { player, .. } | View::Borrowed { player, .. } => {
                player.known_plots.get(&plot)
            }
            View::Observation(o) => o.known_tiles.get(&plot),
        }
    }

    fn known_airfield(&self, plot: PlotId) -> bool {
        let Some(tile) = self.tile(plot) else {
            return false;
        };
        let airfield = if let Some(district) = tile.district {
            match self.view {
                View::KnownGame { game, .. } => {
                    air::base_info(self.rules, game, air::Base::Aerodrome(district)).is_some_and(
                        |(owner, base_plot, _)| owner == Some(self.actor) && base_plot == plot,
                    )
                }
                View::Borrowed { game, player, .. } => {
                    game.districts.get(district).is_some_and(|site| {
                        site.plot == plot
                            && site.kind == "aerodrome"
                            && crate::production::district_operational(site)
                            && player.cities.contains(&site.city)
                            && game.cities.get(site.city).is_some_and(|city| {
                                city.owner == self.actor && city.districts.contains(&district)
                            })
                    })
                }
                View::Observation(o) => o.owned_districts.iter().any(|(id, d)| {
                    *id == district
                        && d.plot == plot
                        && d.kind == "aerodrome"
                        && crate::production::district_operational(d)
                }),
            }
        } else {
            air::known_airstrip_site(tile, self.actor)
        };
        if !airfield {
            return false;
        }
        let shared = tile.district.is_none() && tile.owner.is_none();
        match self.view {
            View::Borrowed {
                game,
                sightings: Some(sightings),
                ..
            } => !sightings.current_units_at(plot).any(|(_, unit)| {
                query::at_war(game, self.actor, unit.owner)
                    && airfield_blocker(
                        self.rules,
                        unit.hp,
                        &unit.kind,
                        unit.embarked,
                        unit.patrolling,
                        shared,
                    )
            }),
            View::KnownGame { game, .. } | View::Borrowed { game, .. } => {
                !game.units.iter().any(|(id, u)| {
                    u.plot == plot
                        && query::at_war(game, self.actor, u.owner)
                        && airfield_blocker(
                            self.rules,
                            u.hp,
                            &u.kind,
                            u.embarked,
                            air_patrol(game, id, plot),
                            shared,
                        )
                        && visibility::unit_visible(self.rules, game, self.actor, id)
                })
            }
            View::Observation(o) => !o.units.iter().any(|(_, u)| {
                u.plot == plot
                    && o.known_players.get(&u.owner).is_some_and(|p| p.at_war)
                    && airfield_blocker(self.rules, u.hp, &u.kind, u.embarked, u.patrolling, shared)
            }),
        }
    }

    fn launch_range(&self, id: UnitId, u: &Unit) -> Option<u32> {
        if u.owner != self.actor
            || u.hp <= 0
            || u.movement.is_empty()
            || u.embarked
            || !self
                .rules
                .units
                .get(u.kind.as_str())
                .is_some_and(|def| def.can_paradrop && def.domain == Domain::Land)
            || !military(self.rules, u)
        {
            return None;
        }
        let origin = self.tile(u.plot).filter(|p| query::is_passable_land(p))?;
        let friendly = match self.view {
            View::KnownGame { game, .. } => {
                if is_escorted(game, id)
                    || query::zone_of_control_with(
                        self.rules,
                        game,
                        self.actor,
                        u.plot,
                        Domain::Land,
                        |id| visibility::unit_visible(self.rules, game, self.actor, id),
                    )
                {
                    return None;
                }
                territory::from_game(game, self.actor, origin.owner).is_friendly()
            }
            View::Borrowed {
                game,
                player,
                sightings,
            } => {
                if is_escorted(game, id)
                    || movement::borrowed_land_zone_of_control(
                        self.rules,
                        game,
                        self.actor,
                        player,
                        u.plot,
                        sightings.is_some(),
                    )
                {
                    return None;
                }
                territory::from_visible_border(game, self.actor, player, origin.owner).is_friendly()
            }
            View::Observation(o) => {
                if o.domains
                    .tactics
                    .as_ref()?
                    .units
                    .get(&id)
                    .is_some_and(|s| s.escort.is_some())
                    || movement::observed_zone_of_control(
                        self.rules,
                        o,
                        self.geometry,
                        u.plot,
                        false,
                    )
                {
                    return None;
                }
                territory::from_observation(o, origin.owner).is_friendly()
            }
        };
        if launch_sites(self.geometry, u.plot).any(|p| self.known_airfield(p)) {
            Some(AIRFIELD_RANGE)
        } else {
            friendly.then_some(RANGE)
        }
    }

    fn known_landing(&self, id: UnitId, unit: &Unit, to: PlotId, range: u32) -> bool {
        if !self
            .geometry
            .distance(unit.plot, to)
            .is_some_and(|d| d > 0 && d <= range)
        {
            return false;
        }
        let Some(tile) = self.tile(to) else {
            return false;
        };
        if !landing_land(self.actor, tile) {
            return false;
        }
        match self.view {
            View::KnownGame { game, .. } => {
                let wonder_blocked =
                    geography::natural_wonder_at(game, to).is_some_and(|(id, kind)| {
                        !definition(kind).passable
                            && game
                                .systems
                                .geography
                                .knowledge
                                .get(&self.actor)
                                .is_some_and(|known| known.wonders.contains(&id))
                    });
                !wonder_blocked
                    && !crate::fortifications::blocks_entry(game, self.actor, to)
                    && movement::territorial_entry_allowed(self.rules, game, id, tile.owner)
            }
            View::Borrowed { game, .. } => {
                let wonder_blocked =
                    geography::natural_wonder_at(game, to).is_some_and(|(id, kind)| {
                        !definition(kind).passable
                            && game
                                .systems
                                .geography
                                .knowledge
                                .get(&self.actor)
                                .is_some_and(|known| known.wonders.contains(&id))
                    });
                let fortified = tile
                    .district
                    .and_then(|id| game.districts.get(id))
                    .is_some_and(|site| {
                        site.plot == to
                            && site
                                .fortification
                                .as_ref()
                                .is_some_and(|defense| defense.inner_hp > 0)
                            && game
                                .cities
                                .get(site.city)
                                .is_some_and(|city| city.owner != self.actor)
                    });
                !wonder_blocked
                    && !fortified
                    && movement::territorial_entry_allowed(self.rules, game, id, tile.owner)
            }
            View::Observation(o) => {
                let wonder_blocked =
                    o.geography.wonders.values().any(|wonder| {
                        wonder.tiles.contains(&to) && !definition(wonder.kind).passable
                    });
                !wonder_blocked
                    && !tile
                        .district
                        .and_then(|id| o.domains.tactics.as_ref()?.fortified_sites.get(&id))
                        .is_some_and(|site| site.owner != self.actor && site.inner_hp > 0)
                    && movement::observed_territorial_entry_allowed(
                        self.rules, o, id, unit, tile.owner,
                    )
            }
        }
    }

    fn known_blockers(&self) -> BTreeSet<PlotId> {
        let person_blocks = |person: &GreatPersonOccupant| {
            person.blocks(OccupancyLayer::LandCombat, self.actor, None)
        };
        match self.view {
            View::Borrowed {
                game,
                player,
                sightings: Some(sightings),
            } => player
                .units
                .iter()
                .filter_map(|&id| {
                    let unit = game.units.get(id).filter(|unit| unit.owner == self.actor)?;
                    game_landing_blocker(self.rules, game, self.actor, id, unit)
                        .then_some(unit.plot)
                })
                .chain(sightings.units.current_entries().filter_map(|(_, unit)| {
                    (player.visible.contains(&unit.plot)
                        && unit.hp > 0
                        && landing_blocker(
                            self.rules,
                            &unit.kind,
                            unit.embarked,
                            false,
                            query::at_war(game, self.actor, unit.owner),
                            unit.patrolling,
                        ))
                    .then_some(unit.plot)
                }))
                .chain(
                    query::great_person_occupants(game, |plot| player.visible.contains(&plot))
                        .filter(person_blocks)
                        .map(|person| person.plot),
                )
                .collect(),
            View::KnownGame { game, player } | View::Borrowed { game, player, .. } => game
                .units
                .iter()
                .filter_map(|(id, u)| {
                    (game_landing_blocker(self.rules, game, self.actor, id, u)
                        && visibility::unit_visible(self.rules, game, self.actor, id))
                    .then_some(u.plot)
                })
                .chain(
                    query::great_person_occupants(game, |plot| player.visible.contains(&plot))
                        .filter(person_blocks)
                        .map(|person| person.plot),
                )
                .collect(),
            View::Observation(o) => o
                .units
                .iter()
                .filter_map(|(_, u)| {
                    (u.hp > 0
                        && landing_blocker(
                            self.rules,
                            &u.kind,
                            u.embarked,
                            u.owner == self.actor,
                            o.known_players.get(&u.owner).is_some_and(|p| p.at_war),
                            u.patrolling,
                        ))
                    .then_some(u.plot)
                })
                .chain(
                    o.great_person_occupants
                        .iter()
                        .copied()
                        .filter(person_blocks)
                        .map(|person| person.plot),
                )
                .collect(),
        }
    }

    fn borrowed_landing_blocked(&self, to: PlotId) -> bool {
        let View::Borrowed {
            game,
            player,
            sightings,
        } = self.view
        else {
            unreachable!("borrowed landing uses actor knowledge");
        };
        let Some(sightings) = sightings else {
            return game_landing_blocked(self.rules, game, self.actor, to, true);
        };
        player.units.iter().any(|&id| {
            game.units.get(id).is_some_and(|unit| {
                unit.owner == self.actor
                    && unit.plot == to
                    && game_landing_blocker(self.rules, game, self.actor, id, unit)
            })
        }) || sightings.current_units_at(to).any(|(_, unit)| {
            unit.hp > 0
                && landing_blocker(
                    self.rules,
                    &unit.kind,
                    unit.embarked,
                    false,
                    query::at_war(game, self.actor, unit.owner),
                    unit.patrolling,
                )
        }) || query::great_person_occupants(game, |plot| plot == to)
            .any(|person| person.blocks(OccupancyLayer::LandCombat, self.actor, None))
    }

    fn commands(&self, units: impl IntoIterator<Item = (UnitId, &'a Unit)>) -> Vec<Command> {
        let mut blockers = None;
        let mut choices = Vec::new();
        for (id, unit) in units {
            let Some(range) = self.launch_range(id, unit) else {
                continue;
            };
            let blockers = blockers.get_or_insert_with(|| self.known_blockers());
            choices.extend(self.visible().iter().filter_map(|&to| {
                (!blockers.contains(&to) && self.known_landing(id, unit, to, range))
                    .then_some(Command::Paradrop { unit: id, to })
            }));
        }
        choices
    }
}

fn launch_sites(geometry: HexGeometry, origin: PlotId) -> impl Iterator<Item = PlotId> {
    std::iter::once(origin).chain(geometry.neighbors(origin))
}

fn airfield_blocker(
    rules: &Ruleset,
    hp: i32,
    kind: &str,
    embarked: bool,
    patrolling: bool,
    shared: bool,
) -> bool {
    hp > 0
        && ((shared || !embarked) && air::blocking_surface_unit(rules, kind)
            || shared
                && !patrolling
                && rules
                    .units
                    .get(kind)
                    .is_some_and(|d| d.domain == Domain::Air))
}

fn landing_land(actor: PlayerId, tile: &Plot) -> bool {
    query::is_passable_land(tile) && (tile.city.is_none() || tile.owner == Some(actor))
}

fn landing_blocker(
    rules: &Ruleset,
    kind: &str,
    embarked: bool,
    same_owner: bool,
    at_war: bool,
    patrolling: bool,
) -> bool {
    let other = OccupancyLayer::for_unit(rules, kind, embarked);
    if other == Some(OccupancyLayer::Air) {
        at_war && patrolling
    } else {
        query::occupancy_blocks(OccupancyLayer::LandCombat, other, same_owner, kind == "spy")
    }
}

fn air_patrol(game: &Game, id: UnitId, plot: PlotId) -> bool {
    game.systems
        .air
        .aircraft
        .get(&id)
        .is_some_and(|a| a.patrol == Some(plot))
}

fn game_landing_blocker(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: UnitId,
    u: &Unit,
) -> bool {
    u.hp > 0
        && landing_blocker(
            rules,
            &u.kind,
            u.embarked,
            u.owner == actor,
            query::at_war(game, actor, u.owner),
            air_patrol(game, id, u.plot),
        )
}

fn game_landing_blocked(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    to: PlotId,
    known_only: bool,
) -> bool {
    game.units.iter().any(|(id, unit)| {
        unit.plot == to
            && game_landing_blocker(rules, game, actor, id, unit)
            && (!known_only || visibility::unit_visible(rules, game, actor, id))
    }) || query::great_person_occupants(game, |plot| {
        plot == to
            && (!known_only
                || game
                    .players
                    .get(actor)
                    .is_some_and(|p| p.visible.contains(&to)))
    })
    .any(|person| person.blocks(OccupancyLayer::LandCombat, actor, None))
}

pub(crate) struct Plan {
    actor: PlayerId,
    unit: UnitId,
    pub(crate) from: PlotId,
    to: PlotId,
    blocked: bool,
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: UnitId,
    to: PlotId,
) -> Result<Plan, String> {
    let assessment = Assessment::game(rules, game, actor).ok_or("Paradrop unavailable")?;
    let unit = game
        .units
        .get(id)
        .ok_or("Paradrop requires a ready owned unit")?;
    let range = assessment.launch_range(id, unit).ok_or(
        "Paradrop requires a ready unescorted unit on friendly land or near an accessible airfield outside enemy zone of control",
    )?;
    if !assessment.known_landing(id, unit, to, range)
        || game_landing_blocked(rules, game, actor, to, true)
    {
        return Err("Paradrop requires a visible, accessible landing tile within range".into());
    }

    // Concealed facts affect the committed result without changing admission.
    let from = unit.plot;
    let needs_airfield = game.board.distance(from, to).is_some_and(|d| d > RANGE)
        || !territory::from_game(
            game,
            actor,
            game.board.get(from).and_then(|tile| tile.owner),
        )
        .is_friendly();
    let has_airfield = || {
        launch_sites(game.board.geometry(), from).any(|site| {
            let aerodrome = game
                .board
                .get(site)
                .and_then(|tile| tile.district)
                .map(air::Base::Aerodrome);
            [Some(air::Base::Airstrip(site)), aerodrome]
                .into_iter()
                .flatten()
                .any(|base| air::base_access(rules, game, actor, base))
        })
    };
    let blocked = needs_airfield && !has_airfield()
        || !game.board.get(from).is_some_and(query::is_passable_land)
        || !geography::passable(game, from)
        || query::zone_of_control_for_domain(rules, game, actor, from, Domain::Land)
        || !game.board.get(to).is_some_and(|tile| {
            landing_land(actor, tile)
                && movement::territorial_entry_allowed(rules, game, id, tile.owner)
        })
        || !geography::passable(game, to)
        || crate::fortifications::blocks_entry(game, actor, to)
        || game_landing_blocked(rules, game, actor, to, false);
    Ok(Plan {
        actor,
        from,
        to,
        unit: id,
        blocked,
    })
}

pub(super) fn borrowed_options(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &Player,
    sightings: Option<&PlayerEntityKnowledge>,
    id: UnitId,
    unit: &Unit,
) -> Vec<Command> {
    Assessment::borrowed(rules, game, actor, player, sightings).commands([(id, unit)])
}

pub(super) fn borrowed_allows(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &Player,
    sightings: Option<&PlayerEntityKnowledge>,
    id: UnitId,
    to: PlotId,
) -> bool {
    let Some(unit) = game.units.get(id) else {
        return false;
    };
    let assessment = Assessment::borrowed(rules, game, actor, player, sightings);
    assessment.launch_range(id, unit).is_some_and(|range| {
        assessment.known_landing(id, unit, to, range) && !assessment.borrowed_landing_blocked(to)
    })
}

pub(super) fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    Assessment::game(rules, game, actor).map_or_else(Vec::new, |assessment| {
        assessment.commands(
            game.players
                .get(actor)
                .unwrap()
                .units
                .iter()
                .filter_map(|&id| Some((id, game.units.get(id)?))),
        )
    })
}

pub(super) fn action_options(rules: &Ruleset, o: &Observation) -> Vec<Command> {
    Assessment::observed(rules, o).map_or_else(Vec::new, |assessment| {
        assessment.commands(
            o.units
                .iter()
                .filter_map(|(id, u)| Some((*id, u.owned.as_deref()?))),
        )
    })
}

pub(crate) fn apply_prepared(rules: &Ruleset, game: &mut Game, plan: Plan) -> Vec<String> {
    if plan.blocked {
        let unit = game
            .units
            .get_mut(plan.unit)
            .expect("prepared Paradrop unit");
        unit.mark_activity();
        unit.movement = MovementPoints::ZERO;
        return vec!["Paradrop aborted: route unavailable".into()];
    }

    move_escort(rules, game, plan.unit, plan.to, MovementPoints::ZERO);
    let mut events = on_unit_enter(rules, game, plan.unit);
    geography::unit_moved(rules, game, plan.unit);
    crate::religion::on_unit_moved(rules, game);
    let to = game.units.get(plan.unit).map_or(plan.to, |unit| unit.plot);
    crate::engine::emit_game_event(
        game,
        crate::engine::GameEvent::UnitMoved {
            actor: plan.actor,
            unit: plan.unit,
            from: plan.from,
            to,
        },
    );
    events.push(format!("Unit {} paradropped to {}", plan.unit.0, plan.to.0));
    events
}
