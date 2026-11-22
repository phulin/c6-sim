use super::*;
use crate::{
    engine::{AttackTarget, Command},
    hex::HexGeometry,
    ids::{CityId, PlayerId},
    model::{Game, Player, PlayerKind, Plot, Unit},
    research::ResearchKind,
    rules::Ruleset,
    tactics::EscortGroup,
    visibility::{Observation as PlayerObservation, intelligence::PlayerEntityKnowledge},
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Observation {
    pub visible_villages: BTreeSet<PlotId>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub visible_outposts: BTreeSet<PlotId>,
    /// Only this observer's own camp assignments.
    pub missions: BTreeMap<UnitId, UnitMission>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum UnitMission {
    Guard,
    Scout { return_to: Option<PlotId> },
    Raid { destination: Option<PlotId> },
    Captive { outpost: Option<PlotId> },
}

pub fn observe(game: &Game, actor: PlayerId) -> Observation {
    let mut view = observe_movement(game, actor);
    let assignments = &game.systems.npc;
    // Captures in older saves have an origin but no saved outpost association.
    let legacy = (barbarian(game) == Some(actor)).then_some(&game.systems.tactics.civilian_origins);
    view.missions = assignments
        .units
        .keys()
        .chain(assignments.captives.keys())
        .chain(legacy.into_iter().flat_map(|origins| origins.keys()))
        .filter_map(|&id| {
            unit_mission(game, actor, id, legacy.is_some()).map(|mission| (id, mission))
        })
        .collect();
    view
}

fn unit_mission(
    game: &Game,
    actor: PlayerId,
    id: UnitId,
    legacy_captives: bool,
) -> Option<UnitMission> {
    game.units.get(id).filter(|unit| unit.owner == actor)?;
    let npc = &game.systems.npc;
    if let Some(&tribe) = npc.captives.get(&id) {
        let outpost = tribe.and_then(|index| npc.camp_history.get(index as usize).copied());
        return Some(UnitMission::Captive { outpost });
    }
    if let Some(unit) = npc.units.get(&id) {
        return Some(match unit.role {
            Role::Guardian => UnitMission::Guard,
            Role::Scout { report } => UnitMission::Scout {
                return_to: report.map(|_| unit.home),
            },
            Role::Raider { target } => UnitMission::Raid {
                destination: target.map(|target| target.plot),
            },
        });
    }
    (legacy_captives && game.systems.tactics.civilian_origins.contains_key(&id))
        .then_some(UnitMission::Captive { outpost: None })
}

pub(crate) fn observe_movement(game: &Game, actor: PlayerId) -> Observation {
    let Some(player) = game.players.get(actor) else {
        return Observation::default();
    };
    Observation {
        visible_villages: game
            .systems
            .npc
            .villages
            .intersection(&player.visible)
            .copied()
            .collect(),
        visible_outposts: game
            .world
            .camps
            .keys()
            .copied()
            .filter(|plot| player.visible.contains(plot))
            .collect(),
        ..Default::default()
    }
}

/// The policy's scoring inputs at an actor's decision boundary.
pub(crate) enum PolicyFacts<'a> {
    Observed(&'a PlayerObservation),
    Borrowed(BorrowedPolicyFacts<'a>),
}

pub(crate) struct BorrowedPolicyFacts<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    entities: Option<&'a PlayerEntityKnowledge>,
    legacy_captives: bool,
}

impl<'a> PolicyFacts<'a> {
    pub(crate) fn borrowed(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
        entities: Option<&'a PlayerEntityKnowledge>,
    ) -> Self {
        Self::Borrowed(BorrowedPolicyFacts {
            rules,
            game,
            actor,
            player,
            entities,
            legacy_captives: player.kind == PlayerKind::Barbarian && barbarian(game) == Some(actor),
        })
    }

    pub(crate) fn kind(&self) -> PlayerKind {
        self.player().kind
    }

    fn player(&self) -> &'a Player {
        match self {
            Self::Observed(o) => &o.player,
            Self::Borrowed(facts) => facts.player,
        }
    }

    pub(crate) fn has_cities(&self) -> bool {
        !self.player().cities.is_empty()
    }

    pub(crate) fn needs_research(&self, kind: ResearchKind) -> bool {
        kind.track(self.player()).selected.is_none()
    }

    pub(crate) fn needs_production(&self, id: CityId) -> bool {
        match self {
            Self::Observed(o) => o.cities.iter().any(|(city, c)| {
                *city == id && c.owned.as_ref().is_some_and(|c| c.production.is_none())
            }),
            Self::Borrowed(facts) => facts
                .game
                .cities
                .get(id)
                .is_some_and(|c| c.owner == facts.actor && c.production.is_none()),
        }
    }

    pub(crate) fn has_builder(&self) -> bool {
        let builder = |kind: &str| kind.to_ascii_uppercase().contains("BUILDER");
        match self {
            Self::Observed(o) => o
                .units
                .iter()
                .any(|(_, unit)| unit.owner == o.player_id && builder(&unit.kind)),
            Self::Borrowed(facts) => facts
                .game
                .units
                .iter()
                .any(|(_, unit)| unit.owner == facts.actor && builder(&unit.kind)),
        }
    }

    pub(crate) fn known_plot(&self, plot: PlotId) -> Option<&'a Plot> {
        match self {
            Self::Observed(o) => o.known_tiles.get(&plot),
            Self::Borrowed(facts) => facts.player.known_plots.get(&plot),
        }
    }

    pub(crate) fn geometry(&self) -> Option<HexGeometry> {
        let (width, height, wrap_x) = match self {
            Self::Observed(o) => (o.width, o.height, o.wrap_x),
            Self::Borrowed(facts) => {
                let board = &facts.game.board;
                (board.width, board.height, board.wrap_x)
            }
        };
        HexGeometry::new(width, height, wrap_x)
    }

    fn observed_unit(&self, id: UnitId) -> Option<&'a crate::visibility::UnitView> {
        let Self::Observed(o) = self else {
            return None;
        };
        o.units
            .iter()
            .find(|(unit, _)| *unit == id)
            .map(|(_, unit)| unit)
    }

    pub(crate) fn owned_unit(&self, id: UnitId) -> Option<&'a Unit> {
        match self {
            Self::Observed(_) => self.observed_unit(id)?.owned.as_deref(),
            Self::Borrowed(facts) => facts
                .game
                .units
                .get(id)
                .filter(|unit| unit.owner == facts.actor),
        }
    }

    pub(crate) fn unit_identity(&self, id: UnitId) -> Option<(PlotId, &'a str)> {
        match self {
            Self::Observed(_) => self
                .observed_unit(id)
                .map(|unit| (unit.plot, unit.kind.as_str())),
            Self::Borrowed(_) => self
                .owned_unit(id)
                .map(|unit| (unit.plot, unit.kind.as_str())),
        }
    }

    pub(crate) fn escort_group(&self, id: UnitId) -> Option<EscortGroup<'a>> {
        let units = match self {
            Self::Observed(o) => &o.domains.tactics.as_ref()?.units,
            Self::Borrowed(facts) => &facts.game.systems.tactics.units,
        };
        let group = crate::tactics::escort_group_from(units, id)
            .ok()
            .flatten()?;
        // The observation includes only owned escort records. Match it even
        // when an authored state contains a cross-owner group.
        (matches!(self, Self::Observed(_))
            || group.members().all(|id| self.owned_unit(id).is_some()))
        .then_some(group)
    }

    pub(crate) fn mission(&self, id: UnitId) -> Option<UnitMission> {
        match self {
            Self::Observed(o) => o.domains.npc.as_ref()?.missions.get(&id).copied(),
            Self::Borrowed(facts) => {
                unit_mission(facts.game, facts.actor, id, facts.legacy_captives)
            }
        }
    }

    pub(crate) fn home_plots(&self) -> impl Iterator<Item = PlotId> {
        let (observed, borrowed) = match self {
            Self::Observed(o) => (Some(*o), None),
            Self::Borrowed(facts) => (None, Some(facts)),
        };
        observed
            .into_iter()
            .flat_map(|o| {
                o.cities
                    .iter()
                    .filter_map(|(_, c)| (c.owner == o.player_id).then_some(c.plot))
            })
            .chain(borrowed.into_iter().flat_map(|facts| {
                facts
                    .game
                    .cities
                    .iter()
                    .filter_map(|(_, c)| (c.owner == facts.actor).then_some(c.plot))
            }))
    }

    pub(crate) fn foreign_plots(&self) -> impl Iterator<Item = PlotId> {
        let (observed, borrowed) = match self {
            Self::Observed(o) => (Some(*o), None),
            Self::Borrowed(facts) => (None, Some(facts)),
        };
        observed
            .into_iter()
            .flat_map(|o| {
                o.units
                    .iter()
                    .filter_map(|(_, u)| (u.owner != o.player_id).then_some(u.plot))
                    .chain(
                        o.cities
                            .iter()
                            .filter_map(|(_, c)| (c.owner != o.player_id).then_some(c.plot)),
                    )
            })
            .chain(borrowed.into_iter().flat_map(|facts| {
                facts
                    .entities
                    .into_iter()
                    .flat_map(|entities| {
                        entities
                            .units
                            .current_entries()
                            .map(|(_, unit)| unit.plot)
                            .chain(entities.cities.current_entries().map(|(_, city)| city.plot))
                    })
                    .filter(|plot| facts.player.visible.contains(plot))
            }))
    }

    pub(super) fn scout_origin(&self, id: UnitId) -> Option<PlotId> {
        match self {
            Self::Observed(o) => o.units.iter().find_map(|(unit_id, unit)| {
                (*unit_id == id && unit.owner == o.player_id).then_some(unit.plot)
            }),
            Self::Borrowed(_) => self.owned_unit(id).map(|unit| unit.plot),
        }
    }

    pub(super) fn scout_capabilities(
        &self,
        id: UnitId,
    ) -> Option<crate::query::MovementCapabilities> {
        match self {
            Self::Observed(o) => o.unit_movement.get(&id).copied(),
            Self::Borrowed(facts) => {
                self.owned_unit(id)?;
                crate::query::movement_capabilities(facts.rules, facts.game, id)
            }
        }
    }

    pub(super) fn scout_occupied_plots(&self) -> BTreeSet<PlotId> {
        match self {
            Self::Observed(o) => o.units.iter().map(|(_, unit)| unit.plot).collect(),
            Self::Borrowed(facts) => facts
                .player
                .units
                .iter()
                .filter_map(|&id| self.owned_unit(id).map(|unit| unit.plot))
                .chain(facts.entities.into_iter().flat_map(|entities| {
                    entities
                        .units
                        .current_entries()
                        .map(|(_, unit)| unit.plot)
                        .filter(|plot| facts.player.visible.contains(plot))
                }))
                .collect(),
        }
    }

    pub(super) fn scout_blocked_plots(&self) -> BTreeSet<PlotId> {
        let mut blocked = BTreeSet::new();
        match self {
            Self::Observed(o) => {
                blocked.extend(
                    o.cities
                        .iter()
                        .filter(|(_, city)| city.owner != o.player_id)
                        .map(|(_, city)| city.plot),
                );
                if let Some(tactics) = &o.domains.tactics {
                    blocked.extend(
                        tactics
                            .fortified_sites
                            .values()
                            .filter(|site| site.owner != o.player_id && site.inner_hp > 0)
                            .map(|site| site.plot),
                    );
                }
                for wonder in o.geography.wonders.values() {
                    if !crate::geography::definition(wonder.kind).passable {
                        blocked.extend(&wonder.tiles);
                    }
                }
            }
            Self::Borrowed(facts) => {
                if let Some(entities) = facts.entities {
                    blocked.extend(
                        entities
                            .cities
                            .current_entries()
                            .map(|(_, city)| city.plot)
                            .filter(|plot| facts.player.visible.contains(plot)),
                    );
                    blocked.extend(entities.districts.current_entries().filter_map(
                        |(id, district)| (facts.foreign_fort_hp(id)? > 0).then_some(district.plot),
                    ));
                }
                let geography = &facts.game.systems.geography;
                if let Some(knowledge) = geography.knowledge.get(&facts.actor) {
                    for wonder in knowledge
                        .wonders
                        .iter()
                        .filter_map(|id| geography.wonders.get(id))
                    {
                        if !crate::geography::definition(wonder.kind).passable {
                            blocked.extend(wonder.tiles.intersection(&facts.player.discovered));
                        }
                    }
                }
            }
        }
        blocked
    }

    pub(super) fn scout_cliff_blocks(&self, from: PlotId, to: PlotId) -> bool {
        let edge = crate::cliffs::edge(from, to);
        let cliffs = match self {
            Self::Observed(o) => &o.known_cliff_edges,
            Self::Borrowed(facts) => &facts.player.known_cliff_edges,
        };
        if cliffs.get(&edge) != Some(&true) {
            return false;
        }
        let water = |plot| self.known_plot(plot).is_some_and(crate::query::is_water);
        match self {
            Self::Observed(o) => {
                crate::cliffs::observed_surface_blocked(o, from, to, water(from), water(to))
            }
            Self::Borrowed(facts) => crate::cliffs::known_surface_blocked(
                facts.game,
                facts.actor,
                from,
                to,
                water(from),
                water(to),
            ),
        }
    }

    pub(super) fn scout_naval_edge(&self, from: PlotId, to: PlotId) -> bool {
        match self {
            Self::Observed(o) => crate::canals::observed_naval_edge(o, from, to),
            Self::Borrowed(facts) => {
                let ports = |plot| {
                    let Some(tile) = self.known_plot(plot) else {
                        return crate::traversal::Ports::Unknown;
                    };
                    let district = tile
                        .district
                        .and_then(|id| facts.game.districts.get(id))
                        .filter(|district| {
                            facts.player.visible.contains(&district.plot)
                                || facts
                                    .game
                                    .cities
                                    .get(district.city)
                                    .is_some_and(|city| city.owner == facts.actor)
                        });
                    let wonder = facts.game.world.wonder_sites.get(&plot).filter(|site| {
                        facts.player.visible.contains(&plot)
                            || facts
                                .game
                                .cities
                                .get(site.city)
                                .is_some_and(|city| city.owner == facts.actor)
                    });
                    crate::canals::disclosed_ports(
                        district.map(|district| &district.layout),
                        wonder.map(|site| &site.layout),
                    )
                };
                ports(from).admits(to) && ports(to).admits(from)
            }
        }
    }

    pub(crate) fn attack_target_hp(&self, target: AttackTarget) -> Option<i32> {
        match self {
            Self::Observed(o) => match target {
                AttackTarget::Unit(id) => self.observed_unit(id).map(|unit| unit.hp),
                AttackTarget::City(id) => o
                    .cities
                    .iter()
                    .find(|(city, _)| *city == id)
                    .map(|(_, city)| city.hp),
                AttackTarget::District(id) => o
                    .domains
                    .tactics
                    .as_ref()?
                    .fortified_sites
                    .get(&id)
                    .map(|site| site.inner_hp),
            },
            Self::Borrowed(facts) => {
                let entities = facts.entities?;
                match target {
                    AttackTarget::Unit(id) => {
                        let unit = entities.units.current(id)?;
                        facts.player.visible.contains(&unit.plot).then_some(unit.hp)
                    }
                    AttackTarget::City(id) => {
                        let city = entities.cities.current(id)?;
                        facts.player.visible.contains(&city.plot).then_some(city.hp)
                    }
                    AttackTarget::District(id) => facts.foreign_fort_hp(id),
                }
            }
        }
    }
}

impl BorrowedPolicyFacts<'_> {
    fn foreign_fort_hp(&self, id: crate::ids::DistrictId) -> Option<i32> {
        let district = self.entities?.districts.current(id)?;
        if !self.player.visible.contains(&district.plot) {
            return None;
        }
        // The fortification bar is public for a current, still visible site.
        crate::fortifications::observe_site(
            self.rules,
            self.game,
            crate::fortifications::FortifiedSiteId::District(id),
            self.actor,
        )
        .filter(|site| site.owner == district.owner && site.plot == district.plot)
        .map(|site| site.inner_hp)
    }
}

/// Camp policy priorities for callers scoring a single observed command.
pub fn policy_score(o: &PlayerObservation, npc: &Observation, command: &Command) -> Option<i64> {
    PolicyFacts::Observed(o).mission_score(command, &ScoutRoutes::default(), |id| {
        npc.missions.get(&id).copied()
    })
}

impl PolicyFacts<'_> {
    pub(crate) fn score_mission(&self, command: &Command, routes: &ScoutRoutes) -> Option<i64> {
        self.mission_score(command, routes, |id| self.mission(id))
    }

    fn mission_score(
        &self,
        command: &Command,
        routes: &ScoutRoutes,
        mission: impl Fn(UnitId) -> Option<UnitMission>,
    ) -> Option<i64> {
        let (unit, to) = match command {
            Command::MoveUnit { unit, to } => (*unit, *to),
            Command::Attack { attacker, .. } => {
                return matches!(mission(*attacker), Some(UnitMission::Scout { .. })).then_some(0);
            }
            _ => return None,
        };
        let (target, priority) = match mission(unit)? {
            UnitMission::Guard | UnitMission::Captive { .. } => return Some(-9000),
            UnitMission::Scout {
                return_to: Some(home),
            } => {
                const RETURN_PRIORITY: i64 = 7500;
                if let Some(preferred) = routes.preferred(unit, to) {
                    return Some(if preferred {
                        RETURN_PRIORITY + 100
                    } else {
                        900
                    });
                }
                (home, RETURN_PRIORITY)
            }
            UnitMission::Scout { return_to: None } => {
                let frontier = self.frontier(to);
                let route_bonus = if routes.preferred(unit, to) == Some(true) {
                    50
                } else {
                    0
                };
                return Some(1500 + frontier * 100 + route_bonus);
            }
            UnitMission::Raid {
                destination: Some(plot),
            } => (plot, 4500),
            _ => return None,
        };
        let (origin, _) = self.unit_identity(unit)?;
        let geometry = self.geometry()?;
        let before = geometry.distance(origin, target)?;
        let after = geometry.distance(to, target)?;
        Some(if after < before {
            priority + 100 * i64::from(before - after)
        } else if after == before {
            900
        } else {
            200
        })
    }

    pub(crate) fn frontier(&self, plot: PlotId) -> i64 {
        let mut neighbors = [PlotId(0); 6];
        self.geometry().map_or(0, |geometry| {
            geometry
                .neighbors_into(plot, &mut neighbors)
                .iter()
                .filter(|&&neighbor| self.known_plot(neighbor).is_none())
                .count() as i64
        })
    }
}
