use super::*;
use crate::{
    engine::{AttackMode, AttackTarget, Command},
    hex::HexGeometry,
    ids::{CityId, Id, PlayerId},
    model::{Game, Player, PlayerKind, Plot, Unit},
    research::ResearchKind,
    rules::Ruleset,
    tactics::EscortGroup,
    visibility::intelligence::PlayerEntityKnowledge,
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum UnitMission {
    Guard,
    Scout { return_to: Option<PlotId> },
    Raid { destination: Option<PlotId> },
    CityAttack { destination: PlotId },
    Captive { outpost: Option<PlotId> },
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
    if let Some((home, operation)) = operations::unit_operation(game, id) {
        let destination = operation
            .movement_goal(home)
            .map_or(operation.target.plot, |(plot, _)| plot);
        return Some(match operation.kind {
            StockOperationKind::Raid => UnitMission::Raid {
                destination: Some(destination),
            },
            StockOperationKind::CityAttack => UnitMission::CityAttack { destination },
        });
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
    // Captures in older saves have an origin but no saved outpost association.
    (legacy_captives && game.systems.tactics.civilian_origins.contains_key(&id))
        .then_some(UnitMission::Captive { outpost: None })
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
        (self.kind() != PlayerKind::Barbarian) && kind.track(self.player()).selected.is_none()
    }

    pub(crate) fn needs_production(&self, id: CityId) -> bool {
        self.game
            .cities
            .get(id)
            .is_some_and(|c| c.owner == self.actor && c.production.is_none())
    }

    pub(crate) fn has_builder(&self) -> bool {
        let builder = |kind| kind == UnitKind::Builder;
        self.game
            .units
            .iter()
            .any(|(_, unit)| unit.owner == self.actor && builder(unit.kind))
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

    pub(crate) fn unit_identity(&self, id: UnitId) -> Option<(PlotId, UnitKind)> {
        self.owned_unit(id).map(|unit| (unit.plot, unit.kind))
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

    pub(crate) fn is_captive(&self, id: UnitId) -> bool {
        let npc = &self.game.systems.npc;
        let captive = npc.captives.contains_key(&id)
            || self.legacy_captives
                && self.game.systems.tactics.civilian_origins.contains_key(&id)
                // An ordinary mission takes precedence over a legacy origin.
                && !npc.units.contains_key(&id)
                && operations::unit_operation(self.game, id).is_none();
        captive && self.owned_unit(id).is_some()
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

    pub(super) fn scout_has_charted_board(&self, geometry: HexGeometry) -> bool {
        let known = &self.player.known_plots;
        let plot_count = geometry.plot_count();
        // Distinct keys starting at zero cover the board when there are as
        // many keys as plots and all keys are inside the board.
        known.len() == plot_count
            && known
                .last_key_value()
                .is_some_and(|(&last, _)| last.index() < plot_count)
    }

    pub(super) fn scout_origin(&self, id: UnitId) -> Option<PlotId> {
        self.owned_unit(id).map(|unit| unit.plot)
    }

    pub(super) fn scout_returns_to_ring(&self, id: UnitId, home: PlotId) -> bool {
        self.game
            .world
            .camps
            .get(&home)
            .is_some_and(|camp| camp.scouting.has_selected_returning_scout(id))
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
                    blocked.extend(
                        wonder
                            .tiles
                            .iter()
                            .filter(|plot| self.player.discovered.contains(plot)),
                    );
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
            AttackTarget::Plot(_) => None,
        }
    }

    pub(crate) fn plot_defender(
        &self,
        attacker: UnitId,
        mode: AttackMode,
        plot: PlotId,
    ) -> Option<crate::tactics::combat_assessment::DisclosedPlotDefender> {
        crate::tactics::combat_assessment::disclosed_plot_defender(
            self.rules,
            self.game,
            self.actor,
            self.entities?,
            attacker,
            mode,
            plot,
        )
    }

    pub(crate) fn attacks_city(
        &self,
        attacker: UnitId,
        mode: AttackMode,
        target: AttackTarget,
    ) -> bool {
        match target {
            AttackTarget::City(_) => true,
            AttackTarget::Plot(plot) => self
                .plot_defender(attacker, mode, plot)
                .is_some_and(|defender| defender.city),
            _ => false,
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
        crate::fortifications::site(
            self.rules,
            self.game,
            crate::fortifications::FortifiedSiteId::District(id),
        )
        .filter(|site| site.owner == district.owner && site.plot == district.plot)
        .map(|site| site.inner_hp)
    }
}

impl PolicyFacts<'_> {
    pub(crate) fn score_mission(&self, command: &Command, routes: &ScoutRoutes) -> Option<i64> {
        match command {
            Command::MoveUnit { unit, to } => self.movement_mission_score(*unit, *to, routes),
            Command::Attack {
                attacker,
                mode,
                target,
            } => self
                .attack_mission_score(*attacker, || self.attacks_city(*attacker, *mode, *target)),
            _ => self.operation_score(command),
        }
    }

    fn operation_score(&self, command: &Command) -> Option<i64> {
        use crate::{systems::SystemCommand, tactics::Command as Tactical};
        let Command::System(SystemCommand::Tactics(
            Tactical::Pillage { unit, .. } | Tactical::CoastalRaid { unit, .. },
        )) = command
        else {
            return None;
        };
        let (_, operation) = operations::unit_operation(self.game, *unit)?;
        matches!(operation.stage, StockOperationStage::Harassing { .. }).then_some(9500)
    }

    pub(crate) fn attack_mission_score(
        &self,
        unit: UnitId,
        attacks_city: impl FnOnce() -> bool,
    ) -> Option<i64> {
        if operations::unit_operation(self.game, unit).is_some_and(|(_, operation)| {
            matches!(operation.stage, StockOperationStage::Harassing { .. })
        }) && attacks_city()
            || matches!(self.mission(unit), Some(UnitMission::Scout { .. }))
        {
            Some(0)
        } else {
            None
        }
    }

    fn operation_movement_score(&self, unit: UnitId, to: PlotId) -> Option<i64> {
        let (home, operation) = operations::unit_operation(self.game, unit)?;
        if matches!(operation.stage, StockOperationStage::Harassing { .. })
            && self.known_plot(to).is_some_and(|tile| {
                tile.owner
                    .is_some_and(|owner| crate::query::at_war(self.game, self.actor, owner))
                    && tile
                        .improvement
                        .as_ref()
                        .is_some_and(|improvement| !improvement.pillaged)
            })
        {
            return Some(5500);
        }
        let (target, radius) = operation.movement_goal(home)?;
        let (origin, _) = self.unit_identity(unit)?;
        let geometry = self.geometry()?;
        let before = geometry.distance(origin, target)?.saturating_sub(radius);
        let after = geometry.distance(to, target)?.saturating_sub(radius);
        Some(if after < before {
            let priority = if operation.stage == StockOperationStage::Returning {
                9000
            } else {
                4500
            };
            priority + 100 * i64::from(before - after)
        } else if before == 0 {
            -200
        } else if after == before {
            900
        } else {
            200
        })
    }

    /// Maximum fixed bonus and maximum base for a score that increases
    /// by 100 per hex of progress towards a disclosed goal.
    pub(crate) fn movement_score_limits(&self, unit: UnitId, kind: UnitKind) -> (i64, i64) {
        let (mut fixed, mut progress) = match self.kind() {
            PlayerKind::Barbarian if kind != UnitKind::Scout => (1600, 4000),
            PlayerKind::CityState | PlayerKind::FreeCities if kind != UnitKind::Scout => {
                (1000, 3000)
            }
            _ => (1600, 0),
        };
        match self.mission(unit) {
            Some(UnitMission::Scout { return_to: None }) => fixed = fixed.max(2150),
            Some(UnitMission::Scout { return_to: Some(_) }) => {
                fixed = fixed.max(7600);
                progress = progress.max(7500);
            }
            Some(
                UnitMission::Raid {
                    destination: Some(_),
                }
                | UnitMission::CityAttack { .. },
            ) => {
                progress = progress.max(4500);
            }
            _ => {}
        }
        if let Some((_, operation)) = operations::unit_operation(self.game, unit) {
            match operation.stage {
                StockOperationStage::Returning => progress = progress.max(9000),
                StockOperationStage::Harassing { .. } => fixed = fixed.max(5500),
                _ => {}
            }
        }
        (fixed, progress)
    }

    pub(crate) fn movement_mission_score(
        &self,
        unit: UnitId,
        to: PlotId,
        routes: &ScoutRoutes,
    ) -> Option<i64> {
        if let Some(score) = self.operation_movement_score(unit, to) {
            return Some(score);
        }
        let (target, priority) = match self.mission(unit)? {
            UnitMission::Guard | UnitMission::Captive { .. } => return Some(-9000),
            UnitMission::Scout {
                return_to: Some(home),
            } => {
                const RETURN_PRIORITY: i64 = 7500;
                if let Some(preferred) = routes.preferred(to) {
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
                let route_bonus = if routes.preferred(to) == Some(true) {
                    50
                } else {
                    0
                };
                return Some(1500 + frontier * 100 + route_bonus);
            }
            UnitMission::Raid {
                destination: Some(plot),
            }
            | UnitMission::CityAttack { destination: plot } => (plot, 4500),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::City, setup::GameConfig};

    #[test]
    fn captive_readiness_agrees_with_public_mission_precedence() {
        let rules = Ruleset::stock();
        let mut game = crate::setup::new_game(&rules, GameConfig::default()).unwrap();
        let actor = barbarian(&game).unwrap();
        let rival = PlayerId(0);
        let home = PlotId(0);
        let city = game.cities.insert(City {
            owner: rival,
            plot: PlotId(1),
            ..Default::default()
        });
        game.players.get_mut(rival).unwrap().cities.push(city);
        let target = RaidTarget {
            city,
            plot: PlotId(1),
        };
        let component = scout_reports::CityComponent::for_target(&game, target).unwrap();
        let unit = game.units.insert(Unit {
            owner: actor,
            ..Default::default()
        });
        let foreign = game.units.insert(Unit {
            owner: rival,
            ..Default::default()
        });
        let matches_mission = |game: &Game, id, expected| {
            let facts =
                PolicyFacts::borrowed(&rules, game, actor, game.players.get(actor).unwrap(), None);
            assert_eq!(facts.is_captive(id), expected);
            assert_eq!(
                facts.is_captive(id),
                matches!(facts.mission(id), Some(UnitMission::Captive { .. }))
            );
        };
        matches_mission(&game, unit, false);
        game.systems.tactics.civilian_origins.insert(unit, rival);
        matches_mission(&game, unit, true);

        let role = Role::Raider {
            target: Some(target),
        };
        game.systems.npc.units.insert(unit, CampUnit { home, role });
        matches_mission(&game, unit, false);
        let mut operation = StockOperation::start(StockOperationKind::Raid, target, component, 0);
        operation.members.insert(unit, role);
        game.world
            .camps
            .entry(home)
            .or_default()
            .stock_operations
            .active = Some(operation);
        matches_mission(&game, unit, false);

        game.systems.npc.captives.insert(unit, None);
        matches_mission(&game, unit, true);
        game.systems.npc.captives.insert(foreign, None);
        matches_mission(&game, foreign, false);
    }
}
