//! A step consumes only local terrain, disclosed occupants and owned movement facts.
use super::*;
use crate::{
    model::{District, DistrictLayout, Player, PlayerKind, Terrain, WonderLayout, WonderSite},
    query::{self, GreatPersonOccupant, MovementCapabilities},
    visibility::intelligence::{PlayerEntityKnowledge, PublicUnit},
};

#[derive(Clone, Copy)]
pub(crate) struct Facts<'a> {
    pub(crate) game: &'a Game,
    pub(crate) actor: PlayerId,
    pub(crate) player: &'a Player,
}

#[derive(Clone, Copy)]
pub(crate) struct Occupant<'a> {
    pub id: UnitId,
    pub owner: PlayerId,
    pub kind: &'a UnitKind,
    pub embarked: bool,
    pub hp: i32,
    pub patrolling: bool,
    pub grounded_at_airfield: bool,
}

impl<'a> From<(UnitId, &'a PublicUnit)> for Occupant<'a> {
    fn from((id, unit): (UnitId, &'a PublicUnit)) -> Self {
        Self {
            id,
            owner: unit.owner,
            kind: &unit.kind,
            hp: unit.hp,
            embarked: unit.embarked,
            patrolling: unit.patrolling,
            grounded_at_airfield: unit.grounded_at_airfield,
        }
    }
}

impl Occupant<'_> {
    pub(super) fn consider_attack_placement_enemy(
        self,
        rules: &Ruleset,
        game: &Game,
        plot: PlotId,
        mover: &UnitKind,
        best: &mut Option<AttackPlacementEnemy>,
    ) {
        let Some(resident) = game.units.get(self.id).filter(|unit| {
            unit.plot == plot && unit.owner == self.owner && &unit.kind == self.kind
        }) else {
            return;
        };
        let mut disclosed;
        let resident = if resident.embarked == self.embarked {
            resident
        } else {
            disclosed = resident.clone();
            disclosed.embarked = self.embarked;
            &disclosed
        };
        AttackPlacementEnemy::consider(best, rules, game, mover, (self.id, resident), || {
            self.patrolling
        });
    }
}

impl<'a> Facts<'a> {
    pub fn actor(self) -> PlayerId {
        self.actor
    }

    pub fn geometry(self) -> Option<HexGeometry> {
        Some(self.game.board.geometry())
    }

    pub fn tile(self, plot: PlotId) -> Option<&'a Plot> {
        self.player.known_plots.get(&plot)
    }

    pub fn visible(self, plot: PlotId) -> bool {
        self.player.visible.contains(&plot)
    }

    pub fn river(self, from: PlotId, to: PlotId) -> bool {
        let Self { game, .. } = self;

        self.tile(from).is_some()
            && self.tile(to).is_some()
            && game.board.is_river_crossing(from, to)
    }

    pub fn wonder(self, plot: PlotId) -> Option<NaturalWonder> {
        let Self {
            game,
            actor,
            player,
        } = self;

        let (id, kind) = crate::geography::natural_wonder_at(game, plot)?;
        if !player.discovered.contains(&plot) {
            return None;
        }
        let known = game.systems.geography.knowledge.get(&actor)?;
        known.wonders.contains(&id).then_some(kind)
    }

    fn visible_or_owned_district(self, plot: PlotId) -> Option<&'a District> {
        let Self { game, actor, .. } = self;
        let district = game.districts.get(self.tile(plot)?.district?)?;
        (district.plot == plot
            && (self.visible(plot)
                || game
                    .cities
                    .get(district.city)
                    .is_some_and(|city| city.owner == actor)))
        .then_some(district)
    }

    fn wonder_site(self, plot: PlotId) -> Option<&'a WonderSite> {
        let Self { game, actor, .. } = self;

        let site = game.world.wonder_sites.get(&plot)?;
        (self.visible(plot)
            || game
                .cities
                .get(site.city)
                .is_some_and(|city| city.owner == actor))
        .then_some(site)
    }

    pub fn deck(self, rules: &Ruleset, plot: PlotId) -> bool {
        self.tile(plot)
            .is_some_and(|tile| self.deck_on(rules, plot, tile))
    }

    pub(super) fn deck_on(self, rules: &Ruleset, plot: PlotId, tile: &Plot) -> bool {
        tile.terrain == Terrain::Coast
            && tile.wonder.is_some()
            && crate::bridges::disclosed_deck(rules, Some(tile), self.wonder_site(plot))
    }

    pub fn bridge_step(self, rules: &Ruleset, from: PlotId, to: PlotId) -> crate::bridges::Step {
        crate::bridges::known_step(rules, self.game, self.actor, from, to)
    }

    pub(super) fn bridge_step_with_tiles(
        self,
        rules: &Ruleset,
        (from, source): (PlotId, Option<&'a Plot>),
        (to, destination): (PlotId, Option<&'a Plot>),
    ) -> crate::bridges::Step {
        // Shore information on a bridge step matters only when a deck exists.
        if ![source, destination]
            .into_iter()
            .flatten()
            .any(|tile| tile.terrain == Terrain::Coast && tile.wonder.is_some())
        {
            return crate::bridges::Step::default();
        }
        let tile = |plot| {
            if plot == from { source } else { destination }
        };
        crate::bridges::disclosed_step(rules, self.game.board.geometry(), from, to, tile, |plot| {
            let tile = tile(plot)?;
            if tile.terrain != Terrain::Coast || tile.wonder.is_none() {
                return None;
            }
            self.wonder_site(plot)
        })
    }

    pub fn naval_access(self, rules: &Ruleset, plot: PlotId) -> bool {
        if self.visible(plot) {
            return crate::canals::naval_access(rules, self.game, plot);
        }
        // Stale plot identity may still support a route. The live City Center
        // access is checked when the ship actually attempts the step.
        self.tile(plot).is_some_and(|tile| tile.city.is_some()) || self.naval_passage(rules, plot)
    }

    pub fn naval_passage(self, rules: &Ruleset, plot: PlotId) -> bool {
        let Some(tile) = self.tile(plot) else {
            return false;
        };
        !self.visible(plot) && tile.district.is_some()
            || self
                .visible_or_owned_district(plot)
                .is_some_and(|district| {
                    crate::canals::is_canal(rules, district.kind)
                        && crate::production::district_operational(district)
                })
            || tile
                .wonder
                .as_ref()
                .is_some_and(|kind| crate::canals::is_panama(rules, *kind))
    }

    fn naval_ports(self, plot: PlotId) -> Option<&'a [PlotId; 2]> {
        self.tile(plot)?;
        if let Some(DistrictLayout::NavalPassage { ports }) =
            self.visible_or_owned_district(plot).map(|d| &d.layout)
        {
            return Some(ports);
        }
        match &self.wonder_site(plot)?.layout {
            WonderLayout::Canal(plan) => Some(&plan.sides),
            _ => None,
        }
    }

    pub fn naval_edge(self, from: PlotId, to: PlotId) -> bool {
        self.naval_ports(from)
            .is_none_or(|ports| ports.contains(&to))
            && self
                .naval_ports(to)
                .is_none_or(|ports| ports.contains(&from))
    }

    pub fn cliff(self, rules: &Ruleset, unit: &Unit, to: PlotId) -> bool {
        self.cliff_with(rules, unit, to, || {
            (
                self.tile(unit.plot),
                self.tile(to),
                self.bridge_step(rules, unit.plot, to),
            )
        })
    }

    pub(super) fn cliff_with(
        self,
        rules: &Ruleset,
        unit: &Unit,
        to: PlotId,
        edge: impl FnOnce() -> (Option<&'a Plot>, Option<&'a Plot>, crate::bridges::Step),
    ) -> bool {
        let Self { game, .. } = self;
        let from = unit.plot;
        self.known_cliff(from, to) && crate::cliffs::land_shore_checks(rules, unit) && {
            let (source, destination, bridge) = edge();
            crate::cliffs::shore_blocked(
                game,
                unit.owner,
                (from, to),
                (source, destination),
                bridge,
                unit.embarked,
            )
        }
    }

    pub(super) fn known_cliff(self, from: PlotId, to: PlotId) -> bool {
        self.player
            .known_cliff_edges
            .get(&crate::cliffs::edge(from, to))
            == Some(&true)
    }

    pub fn embark_facility(self, plot: PlotId) -> bool {
        let Self { game, .. } = self;

        self.visible(plot)
            && game
                .board
                .get(plot)
                .is_some_and(|tile| super::embark_facility(game, tile))
    }

    pub fn capabilities(self, rules: &Ruleset, id: UnitId) -> Option<MovementCapabilities> {
        query::movement_capabilities(rules, self.game, id)
    }

    pub fn full_movement(self, rules: &Ruleset, id: UnitId) -> Option<MovementPoints> {
        let Self { game, .. } = self;

        query::unit_stats(rules, game, id).map(|stats| stats.movement)
    }

    pub fn owned_unit(self, id: UnitId) -> Option<&'a Unit> {
        let unit = self.game.units.get(id)?;
        (unit.owner == self.actor()).then_some(unit)
    }

    pub fn escort(self, id: UnitId) -> Result<Option<tactics::EscortGroup<'a>>, &'static str> {
        let units = &self.game.systems.tactics.units;
        tactics::escort_group_from(units, id)
    }

    pub fn at_war(self, other: PlayerId) -> bool {
        let Self { game, actor, .. } = self;
        query::at_war(game, actor, other)
    }

    pub fn territorial_entry(
        self,
        rules: &Ruleset,
        unit: &Unit,
        caps: Option<&MovementCapabilities>,
        owner: Option<PlayerId>,
    ) -> bool {
        self.territorial_entry_with_class(
            rules,
            unit.kind,
            || {
                rules
                    .units
                    .get(unit.kind)
                    .map(|definition| definition.class)
            },
            caps,
            owner,
        )
    }

    pub(super) fn territorial_entry_with_class(
        self,
        rules: &Ruleset,
        kind: UnitKind,
        class: impl FnOnce() -> Option<UnitClass>,
        caps: Option<&MovementCapabilities>,
        owner: Option<PlayerId>,
    ) -> bool {
        let Some(owner) = owner.filter(|owner| *owner != self.actor()) else {
            return true;
        };
        class().is_some_and(|class| ignores_closed_borders(kind, class))
            || kind == UnitKind::Archaeologist && caps.is_some_and(|c| c.archaeologist_borders)
            || self.at_war(owner)
            || crate::diplomacy::has_open_borders(rules, self.game, owner, self.actor)
    }

    pub(crate) fn stock_enemy_defensive_district(
        self,
        rules: &Ruleset,
        plot: PlotId,
    ) -> Option<&'a District> {
        if !self.visible(plot) {
            return None;
        }
        super::stock_enemy_defensive_district(rules, self.game, self.actor, plot, self.tile(plot)?)
    }

    pub fn foreign_city(self, plot: PlotId, published: bool) -> bool {
        self.visible(plot) && self.visible_foreign_city(plot, self.published_units(published))
    }

    pub(super) fn visible_foreign_city(
        self,
        plot: PlotId,
        knowledge: Option<&PlayerEntityKnowledge>,
    ) -> bool {
        let Self { game, actor, .. } = self;
        if let Some(knowledge) = knowledge {
            return knowledge
                .current_cities_at(plot)
                .any(|(_, city)| city.owner != actor);
        }
        game.board
            .get(plot)
            .and_then(|tile| game.cities.get(tile.city?))
            .is_some_and(|city| city.plot == plot && city.owner != actor)
    }

    pub(crate) fn move_to_target(
        self,
        rules: &Ruleset,
        mover: &Unit,
        plot: PlotId,
        occupants: &[Occupant<'_>],
    ) -> Option<AttackTarget> {
        if !self.visible(plot) {
            return None;
        }
        // This is a route-planning gate. The direct attack resolves the defender
        // from the residents that are visible when the unit reaches this edge.
        (self.move_to_site(rules, plot)
            || occupants.iter().any(|other| {
                move_to_defender(
                    rules,
                    self,
                    mover,
                    plot,
                    (other.kind, other.owner, other.embarked, other.hp),
                )
            }))
        .then_some(AttackTarget::Plot(plot))
    }

    fn move_to_site(self, rules: &Ruleset, plot: PlotId) -> bool {
        let Some(tile) = self.tile(plot) else {
            return false;
        };
        if let Some(id) = tile.city {
            return self
                .game
                .cities
                .get(id)
                .is_some_and(|city| city.plot == plot && self.at_war(city.owner));
        }
        {
            return self.stock_enemy_defensive_district(rules, plot).is_some();
        }
    }

    pub fn visible_village(self, plot: PlotId) -> bool {
        let Self { game, .. } = self;

        self.visible(plot) && game.systems.npc.villages.contains(&plot)
    }

    pub fn visible_outpost(self, plot: PlotId) -> bool {
        let Self { game, .. } = self;

        self.visible(plot) && game.world.camps.contains_key(&plot)
    }

    pub fn player_kind(self) -> PlayerKind {
        self.player.kind
    }

    pub fn people_at(
        self,
        plot: PlotId,
        predicate: impl FnMut(GreatPersonOccupant) -> bool,
    ) -> bool {
        self.visible(plot) && self.visible_people_at(plot, predicate)
    }

    pub(super) fn visible_people_at(
        self,
        plot: PlotId,
        predicate: impl FnMut(GreatPersonOccupant) -> bool,
    ) -> bool {
        query::great_person_occupants(self.game, |at| at == plot).any(predicate)
    }

    pub(crate) fn units_at_with_publication(
        self,
        rules: &Ruleset,
        plot: PlotId,
        published: bool,
        predicate: impl FnMut(Occupant<'a>) -> bool,
    ) -> bool {
        self.units_at_with_disclosure(
            rules,
            (plot, self.game.units.ids_at_plot(plot)),
            || self.visible(plot),
            || self.published_units(published),
            predicate,
        )
    }

    pub(super) fn units_at_with_disclosure(
        self,
        rules: &Ruleset,
        (plot, occupants): (PlotId, &[UnitId]),
        visible: impl FnOnce() -> bool,
        knowledge: impl FnOnce() -> Option<&'a PlayerEntityKnowledge>,
        mut predicate: impl FnMut(Occupant<'a>) -> bool,
    ) -> bool {
        let Self {
            game,
            actor,
            player,
        } = self;
        let live = |id, unit: &'a Unit| Occupant {
            id,
            owner: unit.owner,
            kind: &unit.kind,
            hp: unit.hp,
            embarked: unit.embarked,
            patrolling: crate::air::deployed(game, id),
            grounded_at_airfield: game.systems.air.aircraft.contains_key(&id)
                && crate::air::grounded_at_airfield(rules, game, id, unit),
        };
        let own_match = match occupants {
            [] => false,
            &[id] => {
                let unit = game.units.get(id).unwrap();
                unit.owner == actor
                    && player
                        .units
                        .iter()
                        .filter(|&&owned_id| owned_id == id)
                        .any(|_| predicate(live(id, unit)))
            }
            _ => {
                occupants
                    .iter()
                    .any(|&id| game.units.get(id).unwrap().owner == actor)
                    && player
                        .units
                        .iter()
                        .copied()
                        .filter(|id| occupants.binary_search(id).is_ok())
                        .any(|id| {
                            let unit = game.units.get(id).unwrap();
                            unit.owner == actor && predicate(live(id, unit))
                        })
            }
        };
        if own_match {
            return true;
        }
        if !visible() {
            return false;
        }
        if let Some(knowledge) = knowledge() {
            return knowledge
                .current_units_at(plot)
                .map(Occupant::from)
                .any(predicate);
        }
        // Authored Game values can predate their first visibility publication.
        occupants.iter().copied().any(|id| {
            let unit = game.units.get(id).unwrap();
            unit.owner != actor
                && crate::visibility::unit_visible(rules, game, actor, id)
                && predicate(live(id, unit))
        })
    }

    pub(crate) fn published_units(self, published: bool) -> Option<&'a PlayerEntityKnowledge> {
        if !published {
            return None;
        }
        self.game.systems.entity_knowledge.for_player(self.actor)
    }

    pub(super) fn movement_bonus(self, owner: PlayerId, plot: &Plot) -> i32 {
        let Self { game, .. } = self;
        if !game.players.get(owner).is_some_and(|p| p.alive) {
            return 0;
        }
        game.systems
            .congress
            .competitions
            .iter()
            .filter(|c| {
                c.announced
                    && c.started
                    && !c.resolved
                    && c.deadline > game.turn
                    && c.responses.get(&owner) == Some(&true)
                    && c.kind.aggressor() == plot.owner
            })
            .map(|c| {
                c.kind
                    .armed()
                    .map_or(0, crate::congress::ArmedKind::active_movement)
            })
            .sum::<i32>()
    }

    pub(super) fn projects_zoc(
        self,
        occupant: Occupant<'_>,
        definition: &UnitDef,
        target: ZoneOfControlTarget,
    ) -> bool {
        self.game.units.get(occupant.id).is_some_and(|unit| {
            let suppression = unit
                .promotions
                .contains_id(crate::tactics::PromotionId::Suppression);
            let at_war = || self.at_war(occupant.owner);
            let hostile_faith = |religion| religious_hostility(unit.religion, religion);
            {
                target.stock_source_projects(
                    *occupant.kind,
                    definition,
                    suppression,
                    occupant.embarked,
                    at_war,
                    hostile_faith,
                )
            }
        })
    }
}

/// Actor-scoped navigation for one owned unit. Construction and endpoint checks
/// borrow state. Non-local tunnel traversal is expanded on first step query.
pub(crate) struct Navigation<'a> {
    query: StepQuery<'a, 'a>,
    player: &'a Player,
    tunnels: OnceCell<Vec<PlotId>>,
}

impl<'a> Navigation<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        id: UnitId,
    ) -> Result<Self, &'static str> {
        let player = game.players.get(actor).ok_or("player does not exist")?;
        let facts = Facts {
            game,
            actor,
            player,
        };
        let unit = facts
            .owned_unit(id)
            .filter(|unit| unit.hp > 0)
            .ok_or("unit is not owned")?;
        let definition = crate::unit_orders::route_definition(rules, unit)
            .ok_or("unit requires a domain-specific movement order")?;
        if crate::trade::is_active_trader(game, id) {
            return Err("unit is not owned");
        }
        let query = StepQuery::new(
            rules,
            facts,
            game.board.geometry(),
            PreparedStepMember::new(id, unit, Some(definition)),
            facts.escort(id)?,
            true,
        )?;
        Ok(Self {
            query,
            player,
            tunnels: OnceCell::new(),
        })
    }

    pub(crate) fn with_published_sightings(mut self, published: bool) -> Self {
        self.query.published = published;
        self
    }

    fn tunnels(&self) -> &[PlotId] {
        self.tunnels.get_or_init(|| self.query.tunnel_exits(None))
    }

    pub(crate) fn destinations(&self) -> Vec<PlotId> {
        let mut destinations = Vec::new();
        self.visit_destinations(|_| true, |to| destinations.push(to));
        destinations
    }

    pub(crate) fn visit_destinations(
        &self,
        mut include: impl FnMut(PlotId) -> bool,
        mut visit: impl FnMut(PlotId),
    ) {
        if !self.query.can_step() {
            return;
        }
        let query = &self.query;
        let mut neighbors = [crate::hex::MovementNeighbor::EMPTY; 6];
        let adjacent = query
            .geometry
            .movement_neighbors_into::<false>(query.unit.plot, &mut neighbors);
        let mut destinations = [None; 6];
        let mut sources = crate::movement::portals::TunnelSources::default();
        for (index, &neighbor) in adjacent.iter().enumerate() {
            let destination = query.facts.tile(neighbor.plot);
            destinations[index] = destination;
            sources.record(index, neighbor.plot, destination);
        }
        let tunnels = self
            .tunnels
            .get_or_init(|| query.tunnel_exits(Some(sources)));
        for (&neighbor, destination) in adjacent.iter().zip(destinations) {
            let to = neighbor.plot;
            if !include(to) {
                continue;
            }
            let edge = RouteEdge {
                to,
                slot: Some(neighbor.slot),
                tunnel: tunnels.contains(&to),
            };
            if query.assess::<false>(edge, destination) != StepAssessment::Blocked {
                visit(to);
            }
        }
        for &to in tunnels {
            if adjacent.iter().any(|neighbor| neighbor.plot == to)
                || !include(to)
                || to == query.unit.plot
                || query.geometry.hex(to).is_none()
            {
                continue;
            }
            let edge = RouteEdge {
                to,
                slot: None,
                tunnel: true,
            };
            if query.assess::<false>(edge, query.facts.tile(to)) != StepAssessment::Blocked {
                visit(to);
            }
        }
    }

    pub(crate) fn accepts_step(&self, to: PlotId) -> bool {
        self.assess::<false>(to) != StepAssessment::Blocked
    }

    pub(crate) fn step(&self, to: PlotId) -> StepAssessment {
        self.assess::<true>(to)
    }

    fn assess<const QUOTE: bool>(&self, to: PlotId) -> StepAssessment {
        let query = &self.query;
        if !query.can_step() || query.unit.plot == to {
            return StepAssessment::Blocked;
        }
        if query.geometry.hex(to).is_none() {
            return StepAssessment::Blocked;
        }
        query.assess::<QUOTE>(
            RouteEdge {
                to,
                slot: query.geometry.movement_edge_slot(query.unit.plot, to),
                tunnel: self.tunnels().contains(&to),
            },
            query.facts.tile(to),
        )
    }

    pub(crate) fn move_to_suggestions(&self) -> Vec<PlotId> {
        self.query.move_to_suggestions()
    }

    pub(crate) fn accepts_move_to(&self, to: PlotId) -> bool {
        crate::unit_orders::validate_move_to_endpoint(
            self.query.unit.plot,
            self.query.geometry,
            to,
            |plot| self.player.known_plots.contains_key(&plot),
        )
        .is_ok()
    }

    pub(crate) fn charted_endpoints(self) -> impl Iterator<Item = PlotId> + 'a {
        let geometry = self.query.geometry;
        let origin = self.query.unit.plot;
        self.player
            .known_plots
            .keys()
            .copied()
            .filter(move |&plot| {
                crate::unit_orders::validate_move_to_endpoint(origin, geometry, plot, |_| true)
                    .is_ok()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::Command, model::Plot, setup::GameConfig, visibility::refresh_visibility};

    const ACTOR: PlayerId = PlayerId(0);
    const OTHER: PlayerId = PlayerId(1);

    fn fixture() -> (Ruleset, Game, PlotId, PlotId) {
        let rules = Ruleset::stock();
        let mut game = crate::setup::new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap();
        game.units = Default::default();
        game.systems.geography = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.visible.clear();
            player.known_plots.clear();
            player.known_cliff_edges.clear();
            player.discovered.clear();
        }
        game.board.plots.fill(Plot::default());
        game.board.clear_rivers();
        game.board.cliff_edges.clear();
        let from = PlotId(game.board.width * 2 + 2);
        let to = PlotId(from.0 + 1);
        (rules, game, from, to)
    }

    fn unit(game: &mut Game, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
        let id = game.units.insert(Unit {
            owner,
            kind,
            plot,
            hp: 100,
            movement: MovementPoints::from_whole(2),
            movement_start: Some(MovementPoints::from_whole(2)),
            attacks_remaining: 1,
            ..Default::default()
        });
        game.players.get_mut(owner).unwrap().units.push(id);
        id
    }

    fn compare_mask(rules: &Ruleset, game: &Game, id: UnitId) {
        let navigation = Navigation::new(rules, game, ACTOR, id).unwrap();
        let view = crate::player_view::PlayerView::new(rules, game).unwrap();
        let mask = view.action_space().unwrap();
        let destinations = view.move_unit_destinations(id);
        let suggestions = view.move_to_suggestions(id);
        assert_eq!(suggestions, navigation.move_to_suggestions());
        for to in game.board.ids() {
            let step = Command::MoveUnit { unit: id, to };
            assert_eq!(
                navigation.accepts_step(to),
                destinations.contains(&to),
                "step to {to:?}"
            );
            assert_eq!(view.allows(&step).unwrap(), destinations.contains(&to));
            assert_eq!(
                mask.contains(&step),
                destinations.contains(&to),
                "mask step to {to:?}"
            );
            let route = Command::MoveTo {
                unit: id,
                destination: to,
            };
            assert_eq!(
                mask.contains(&route),
                suggestions.contains(&to),
                "Move To suggestion {to:?}"
            );
        }
    }

    #[test]
    fn later_destination_projector_overrides_an_earlier_projector_when_the_step_has_room() {
        let geometry = HexGeometry::new(5, 5, false).unwrap();
        let step = PlotId(12);
        let neighbors = geometry.neighbors(step);
        let first = neighbors[0];
        let destination = *neighbors.last().unwrap();
        let controls_step = |plot, _| plot == first || plot == destination;
        assert!(!projectors_on_adjacent_plots(
            geometry,
            (step, Some(destination)),
            controls_step,
            || true
        ));
        assert!(projectors_on_adjacent_plots(
            geometry,
            (step, Some(destination)),
            controls_step,
            || false
        ));
        assert!(projectors_on_adjacent_plots(
            geometry,
            (step, None),
            controls_step,
            || unreachable!()
        ));
    }

    #[test]
    fn observed_zone_of_control_uses_the_published_source_location() {
        let (rules, mut game, from, to) = fixture();
        let mover = unit(&mut game, ACTOR, UnitKind::Warrior, from);
        let source = game
            .board
            .neighbors(to)
            .into_iter()
            .find(|&plot| game.board.distance(from, plot) == Some(2))
            .unwrap();
        let enemy = unit(&mut game, OTHER, UnitKind::Warrior, source);
        game.diplomacy.relation_mut(ACTOR, OTHER).at_war = true;
        game.rebuild_bookkeeping();
        refresh_visibility(&rules, &mut game);

        // The public occupant still projects from the disclosed location until
        // the next visibility publication.
        let distant = game
            .board
            .ids()
            .find(|&plot| game.board.distance(plot, to).is_some_and(|d| d > 3))
            .unwrap();
        game.units.get_mut(enemy).unwrap().plot = distant;
        let controlled = |game: &Game, published| {
            let facts = Facts {
                game,
                actor: ACTOR,
                player: game.players.get(ACTOR).unwrap(),
            };
            stock_fact_zone_of_control(
                &rules,
                facts,
                published,
                (mover, game.units.get(mover).unwrap()),
                (to, None),
                Domain::Land,
            )
        };
        assert!(controlled(&game, true));
        assert!(!controlled(&game, false));

        // The converse must also use only actors' sightings. Live adjacency
        // after the unit returns cannot appear until it is published.
        refresh_visibility(&rules, &mut game);
        game.units.get_mut(enemy).unwrap().plot = source;
        assert!(!controlled(&game, true));
        assert!(controlled(&game, false));
    }

    #[test]
    fn destination_filter_preserves_remaining_neighbor_order() {
        let (rules, mut game, from, to) = fixture();
        let id = unit(&mut game, ACTOR, UnitKind::Warrior, from);
        refresh_visibility(&rules, &mut game);
        let navigation = Navigation::new(&rules, &game, ACTOR, id).unwrap();
        let destinations: Vec<_> = game
            .board
            .neighbors(from)
            .into_iter()
            .filter(|&plot| navigation.accepts_step(plot))
            .collect();
        assert_eq!(navigation.destinations(), destinations);
        assert!(destinations.contains(&to));
        assert!(destinations.len() > 1);
        let expected: Vec<_> = destinations
            .into_iter()
            .filter(|&plot| plot != to)
            .collect();
        let mut filtered = Vec::new();
        navigation.visit_destinations(|plot| plot != to, |plot| filtered.push(plot));
        assert_eq!(filtered, expected);
    }

    #[test]
    fn destination_admission_applies_the_full_allowance_rule_after_landing() {
        let (rules, mut game, from, to) = fixture();
        let id = unit(&mut game, ACTOR, UnitKind::Warrior, from);
        let rough = game.board.get_mut(to).unwrap();
        rough.hills = true;
        rough.feature = Some(Feature::Woods);
        game.board.set_river(from, to, true);
        refresh_visibility(&rules, &mut game);

        let navigation = Navigation::new(&rules, &game, ACTOR, id).unwrap();
        assert!(navigation.destinations().contains(&to));
        assert!(navigation.accepts_step(to));
        assert_eq!(
            navigation.step(to),
            StepAssessment::Known {
                remaining: MovementPoints::ZERO
            }
        );

        game.systems
            .tactics
            .units
            .entry(id)
            .or_default()
            .escort_has_moved = true;
        let navigation = Navigation::new(&rules, &game, ACTOR, id).unwrap();
        assert!(!navigation.destinations().contains(&to));
        assert!(navigation.destinations().iter().any(|&plot| plot != to));
        assert!(!navigation.accepts_step(to));
        assert_eq!(navigation.step(to), StepAssessment::Blocked);
    }

    #[test]
    fn observed_landing_uses_the_requested_publication_or_live_fallback() {
        let (rules, mut game, from, to) = fixture();
        let mover = unit(&mut game, ACTOR, UnitKind::Warrior, from);
        let enemy = unit(&mut game, OTHER, UnitKind::Warrior, to);
        game.diplomacy.relation_mut(ACTOR, OTHER).at_war = true;
        game.rebuild_bookkeeping();
        refresh_visibility(&rules, &mut game);

        let distant = game
            .board
            .ids()
            .find(|&plot| game.board.distance(from, plot).is_some_and(|d| d > 3))
            .unwrap();
        game.units.get_mut(enemy).unwrap().plot = distant;
        let navigation = Navigation::new(&rules, &game, ACTOR, mover).unwrap();
        assert!(!navigation.accepts_step(to));
        let navigation = navigation.with_published_sightings(false);
        assert!(navigation.accepts_step(to));
        assert!(!navigation.with_published_sightings(true).accepts_step(to));

        game.systems.entity_knowledge = Default::default();
        game.units.get_mut(enemy).unwrap().plot = to;
        let navigation = Navigation::new(&rules, &game, ACTOR, mover).unwrap();
        assert!(!navigation.accepts_step(to));
    }

    #[test]
    fn occupant_lookup_keeps_owned_roster_order_and_published_positions() {
        let (rules, mut game, from, to) = fixture();
        let _mover = unit(&mut game, ACTOR, UnitKind::Warrior, from);
        let first = unit(&mut game, ACTOR, UnitKind::Warrior, to);
        let second = unit(&mut game, ACTOR, UnitKind::Builder, to);
        let foreign = unit(&mut game, OTHER, UnitKind::Warrior, to);
        refresh_visibility(&rules, &mut game);

        game.units.get_mut(foreign).unwrap().plot = from;
        game.players.get_mut(ACTOR).unwrap().units.reverse();
        let occupants = |game: &Game, published| {
            let facts = Facts {
                game,
                actor: ACTOR,
                player: game.players.get(ACTOR).unwrap(),
            };
            let mut ids = Vec::new();
            facts.units_at_with_publication(&rules, to, published, |occupant| {
                ids.push(occupant.id);
                false
            });
            ids
        };
        assert_eq!(occupants(&game, true), [second, first, foreign]);
        assert_eq!(occupants(&game, false), [second, first]);

        game.units.get_mut(first).unwrap().plot = from;
        assert_eq!(occupants(&game, true), [second, foreign]);
        game.players
            .get_mut(ACTOR)
            .unwrap()
            .units
            .retain(|id| *id != second);
        assert_eq!(occupants(&game, true), [foreign]);
        assert!(occupants(&game, false).is_empty());
    }

    #[test]
    fn naval_escort_distinguishes_visible_fogged_and_blocked_arrivals() {
        use crate::{research::membership::TechnologyId, tactics::EscortMembership};

        let (rules, mut game, from, visible) = fixture();
        let neighbors = game.board.neighbors(from);
        let mut other_neighbors = neighbors.into_iter().filter(|&plot| plot != visible);
        let fogged = other_neighbors.next().unwrap();
        let occupied = other_neighbors.next().unwrap();
        for plot in [from, visible, fogged, occupied] {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        }
        game.players
            .get_mut(ACTOR)
            .unwrap()
            .technologies
            .insert(TechnologyId::Shipbuilding);
        let ship = unit(&mut game, ACTOR, UnitKind::Jong, from);
        let passenger = unit(&mut game, ACTOR, UnitKind::Warrior, from);
        game.units.get_mut(passenger).unwrap().embarked = true;
        let blocker = unit(&mut game, ACTOR, UnitKind::Warrior, occupied);
        game.units.get_mut(blocker).unwrap().embarked = true;
        let roster = &mut game.systems.tactics.units;
        roster.entry(ship).or_default().escort = Some(EscortMembership::Anchor {
            companions: vec![passenger],
        });
        roster.entry(passenger).or_default().escort =
            Some(EscortMembership::Companion { anchor: ship });
        game.rebuild_bookkeeping();
        refresh_visibility(&rules, &mut game);
        let player = game.players.get_mut(ACTOR).unwrap();
        assert!(player.known_plots.contains_key(&fogged));
        player.visible.remove(&fogged);

        for id in [ship, passenger] {
            let navigation = Navigation::new(&rules, &game, ACTOR, id).unwrap();
            assert_eq!(navigation.destinations(), vec![visible, fogged]);
            assert_eq!(
                navigation.step(visible),
                StepAssessment::Known {
                    remaining: MovementPoints::ONE
                },
            );
            assert_eq!(navigation.step(fogged), StepAssessment::Conditional);
            assert_eq!(navigation.step(occupied), StepAssessment::Blocked);
            assert!(navigation.accepts_step(fogged));
            assert!(!navigation.accepts_step(occupied));
        }
    }

    #[test]
    fn move_to_admits_charted_endpoints_without_movement_or_local_suggestions() {
        let (rules, mut game, from, to) = fixture();
        let id = unit(&mut game, ACTOR, UnitKind::Warrior, from);
        let distant = PlotId(from.0 + game.board.width * 4);
        let uncharted = PlotId(distant.0 + 1);
        game.units.get_mut(id).unwrap().movement = MovementPoints::ZERO;
        refresh_visibility(&rules, &mut game);
        let player = game.players.get_mut(ACTOR).unwrap();
        player.known_plots.insert(
            distant,
            Plot {
                terrain: Terrain::Mountain,
                ..Default::default()
            },
        );
        player.known_plots.insert(PlotId(u32::MAX), Plot::default());
        let navigation = Navigation::new(&rules, &game, ACTOR, id).unwrap();
        assert!(navigation.destinations().is_empty());
        assert!(navigation.move_to_suggestions().contains(&to));
        assert!(!navigation.move_to_suggestions().contains(&distant));
        assert!(navigation.accepts_move_to(distant));
        assert!(!navigation.accepts_move_to(from));
        assert!(!navigation.accepts_move_to(uncharted));
        assert!(!navigation.accepts_move_to(PlotId(u32::MAX)));
        assert!(navigation.charted_endpoints().any(|plot| plot == distant));
        assert!(Navigation::new(&rules, &game, OTHER, id).is_err());
        compare_mask(&rules, &game, id);
    }
}
