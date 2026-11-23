use super::*;
use crate::{
    engine::{AttackTarget, Command},
    hex::HexGeometry,
    ids::{CityId, PlayerId},
    model::{Game, Player, PlayerKind, Plot, Unit},
    research::ResearchKind,
    rules::Ruleset,
    tactics::EscortGroup,
    visibility::intelligence::PlayerEntityKnowledge,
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
pub(crate) struct PolicyFacts<'a> {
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
        Self {
            rules,
            game,
            actor,
            player,
            entities,
            legacy_captives: player.kind == PlayerKind::Barbarian && barbarian(game) == Some(actor),
        }
    }

    pub(crate) fn kind(&self) -> PlayerKind {
        self.player().kind
    }

    fn player(&self) -> &'a Player {
        self.player
    }

    pub(crate) fn has_cities(&self) -> bool {
        !self.player().cities.is_empty()
    }

    pub(crate) fn needs_research(&self, kind: ResearchKind) -> bool {
        kind.track(self.player()).selected.is_none()
    }

    pub(crate) fn needs_production(&self, id: CityId) -> bool {
        self.game
            .cities
            .get(id)
            .is_some_and(|c| c.owner == self.actor && c.production.is_none())
    }

    pub(crate) fn has_builder(&self) -> bool {
        let builder = |kind: &str| kind.to_ascii_uppercase().contains("BUILDER");
        self.game
            .units
            .iter()
            .any(|(_, unit)| unit.owner == self.actor && builder(&unit.kind))
    }

    pub(crate) fn known_plot(&self, plot: PlotId) -> Option<&'a Plot> {
        self.player.known_plots.get(&plot)
    }

    pub(crate) fn geometry(&self) -> Option<HexGeometry> {
        let (width, height, wrap_x) = {
            let board = &self.game.board;
            (board.width, board.height, board.wrap_x)
        };
        HexGeometry::new(width, height, wrap_x)
    }

    pub(crate) fn owned_unit(&self, id: UnitId) -> Option<&'a Unit> {
        self.game
            .units
            .get(id)
            .filter(|unit| unit.owner == self.actor)
    }

    pub(crate) fn unit_identity(&self, id: UnitId) -> Option<(PlotId, &'a str)> {
        self.owned_unit(id)
            .map(|unit| (unit.plot, unit.kind.as_str()))
    }

    pub(crate) fn escort_group(&self, id: UnitId) -> Option<EscortGroup<'a>> {
        let units = { &self.game.systems.tactics.units };
        let group = crate::tactics::escort_group_from(units, id)
            .ok()
            .flatten()?;
        group
            .members()
            .all(|id| self.owned_unit(id).is_some())
            .then_some(group)
    }

    pub(crate) fn mission(&self, id: UnitId) -> Option<UnitMission> {
        unit_mission(self.game, self.actor, id, self.legacy_captives)
    }

    pub(crate) fn home_plots(&self) -> impl Iterator<Item = PlotId> {
        self.game
            .cities
            .iter()
            .filter_map(|(_, city)| (city.owner == self.actor).then_some(city.plot))
    }

    pub(crate) fn foreign_plots(&self) -> impl Iterator<Item = PlotId> {
        self.entities
            .into_iter()
            .flat_map(|entities| {
                entities
                    .units
                    .current_entries()
                    .map(|(_, unit)| unit.plot)
                    .chain(entities.cities.current_entries().map(|(_, city)| city.plot))
            })
            .filter(|plot| self.player.visible.contains(plot))
    }

    pub(super) fn scout_origin(&self, id: UnitId) -> Option<PlotId> {
        self.owned_unit(id).map(|unit| unit.plot)
    }

    pub(super) fn scout_capabilities(
        &self,
        id: UnitId,
    ) -> Option<crate::query::MovementCapabilities> {
        self.owned_unit(id)?;
        crate::query::movement_capabilities(self.rules, self.game, id)
    }

    pub(super) fn scout_occupied_plots(&self) -> BTreeSet<PlotId> {
        self.player
            .units
            .iter()
            .filter_map(|&id| self.owned_unit(id).map(|unit| unit.plot))
            .chain(self.entities.into_iter().flat_map(|entities| {
                entities
                    .units
                    .current_entries()
                    .map(|(_, unit)| unit.plot)
                    .filter(|plot| self.player.visible.contains(plot))
            }))
            .collect()
    }

    pub(super) fn scout_blocked_plots(&self) -> BTreeSet<PlotId> {
        let mut blocked = BTreeSet::new();
        if let Some(entities) = self.entities {
            blocked.extend(
                entities
                    .cities
                    .current_entries()
                    .map(|(_, city)| city.plot)
                    .filter(|plot| self.player.visible.contains(plot)),
            );
            blocked.extend(
                entities
                    .districts
                    .current_entries()
                    .filter_map(|(id, district)| {
                        (self.foreign_fort_hp(id)? > 0).then_some(district.plot)
                    }),
            );
        }
        let geography = &self.game.systems.geography;
        if let Some(knowledge) = geography.knowledge.get(&self.actor) {
            for wonder in knowledge
                .wonders
                .iter()
                .filter_map(|id| geography.wonders.get(id))
            {
                if !crate::geography::definition(wonder.kind).passable {
                    blocked.extend(wonder.tiles.intersection(&self.player.discovered));
                }
            }
        }

        blocked
    }

    pub(super) fn scout_cliff_blocks(&self, from: PlotId, to: PlotId) -> bool {
        let edge = crate::cliffs::edge(from, to);
        let cliffs = { &self.player.known_cliff_edges };
        if cliffs.get(&edge) != Some(&true) {
            return false;
        }
        let water = |plot| self.known_plot(plot).is_some_and(crate::query::is_water);
        crate::cliffs::known_surface_blocked(
            self.game,
            self.actor,
            from,
            to,
            water(from),
            water(to),
        )
    }

    pub(super) fn scout_naval_edge(&self, from: PlotId, to: PlotId) -> bool {
        let ports = |plot| {
            let Some(tile) = self.known_plot(plot) else {
                return crate::traversal::Ports::Unknown;
            };
            let district = tile
                .district
                .and_then(|id| self.game.districts.get(id))
                .filter(|district| {
                    self.player.visible.contains(&district.plot)
                        || self
                            .game
                            .cities
                            .get(district.city)
                            .is_some_and(|city| city.owner == self.actor)
                });
            let wonder = self.game.world.wonder_sites.get(&plot).filter(|site| {
                self.player.visible.contains(&plot)
                    || self
                        .game
                        .cities
                        .get(site.city)
                        .is_some_and(|city| city.owner == self.actor)
            });
            crate::canals::disclosed_ports(
                district.map(|district| &district.layout),
                wonder.map(|site| &site.layout),
            )
        };
        ports(from).admits(to) && ports(to).admits(from)
    }

    pub(crate) fn attack_target_hp(&self, target: AttackTarget) -> Option<i32> {
        let entities = self.entities?;
        match target {
            AttackTarget::Unit(id) => {
                let unit = entities.units.current(id)?;
                self.player.visible.contains(&unit.plot).then_some(unit.hp)
            }
            AttackTarget::City(id) => {
                let city = entities.cities.current(id)?;
                self.player.visible.contains(&city.plot).then_some(city.hp)
            }
            AttackTarget::District(id) => self.foreign_fort_hp(id),
        }
    }
}

impl PolicyFacts<'_> {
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
