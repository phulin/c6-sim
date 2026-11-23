//! A step consumes only local terrain, disclosed occupants and owned movement facts.
use super::*;
use crate::{
    model::{District, DistrictLayout, Player, PlayerKind, Terrain, WonderLayout, WonderSite},
    query::{self, GreatPersonOccupant, MovementCapabilities},
    traversal::CliffEdge,
};

#[derive(Clone, Copy)]
pub(crate) enum Facts<'a> {
    Snapshot(&'a Observation),
    Borrowed {
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
    },
}

#[derive(Clone, Copy)]
pub(crate) struct Occupant<'a> {
    pub id: UnitId,
    pub owner: PlayerId,
    pub kind: &'a str,
    pub embarked: bool,
    pub hp: i32,
    pub grounded_at_airfield: bool,
}

impl<'a> Occupant<'a> {
    pub fn snapshot(id: UnitId, view: &'a crate::visibility::UnitView) -> Self {
        Self {
            id,
            owner: view.owner,
            kind: &view.kind,
            embarked: view.embarked,
            hp: view.hp,
            grounded_at_airfield: view.grounded_at_airfield,
        }
    }
}

impl<'a> Facts<'a> {
    pub fn actor(self) -> PlayerId {
        match self {
            Self::Snapshot(o) => o.player_id,
            Self::Borrowed { actor, .. } => actor,
        }
    }

    pub fn geometry(self) -> Option<HexGeometry> {
        match self {
            Self::Snapshot(o) => HexGeometry::new(o.width, o.height, o.wrap_x),
            Self::Borrowed { game, .. } => Some(game.board.geometry()),
        }
    }

    pub fn tile(self, plot: PlotId) -> Option<&'a Plot> {
        match self {
            Self::Snapshot(o) => o.known_tiles.get(&plot),
            Self::Borrowed { player, .. } => player.known_plots.get(&plot),
        }
    }

    pub fn visible(self, plot: PlotId) -> bool {
        match self {
            Self::Snapshot(o) => o.visible.contains(&plot),
            Self::Borrowed { player, .. } => player.visible.contains(&plot),
        }
    }

    pub fn river(self, from: PlotId, to: PlotId) -> bool {
        match self {
            Self::Snapshot(o) => o.known_river_edges.contains(&crate::cliffs::edge(from, to)),
            Self::Borrowed { game, .. } => {
                self.tile(from).is_some()
                    && self.tile(to).is_some()
                    && game.board.is_river_crossing(from, to)
            }
        }
    }

    pub fn wonder(self, plot: PlotId) -> Option<NaturalWonder> {
        match self {
            Self::Snapshot(o) => o
                .geography
                .wonders
                .values()
                .find(|w| w.tiles.contains(&plot))
                .map(|w| w.kind),
            Self::Borrowed {
                game,
                actor,
                player,
            } => {
                if !player.discovered.contains(&plot) {
                    return None;
                }
                let known = game.systems.geography.knowledge.get(&actor)?;
                let (id, kind) = crate::geography::natural_wonder_at(game, plot)?;
                known.wonders.contains(&id).then_some(kind)
            }
        }
    }

    fn visible_or_owned_district(self, plot: PlotId) -> Option<&'a District> {
        let Self::Borrowed { game, actor, .. } = self else {
            return None;
        };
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
        match self {
            Self::Snapshot(o) => o.construction.as_ref()?.wonder_sites.get(&plot),
            Self::Borrowed { game, actor, .. } => {
                let site = game.world.wonder_sites.get(&plot)?;
                (self.visible(plot)
                    || game
                        .cities
                        .get(site.city)
                        .is_some_and(|city| city.owner == actor))
                .then_some(site)
            }
        }
    }

    pub fn deck(self, rules: &Ruleset, plot: PlotId) -> bool {
        if let Self::Snapshot(o) = self {
            return crate::bridges::observed_deck(rules, o, plot);
        }
        self.tile(plot)
            .zip(self.wonder_site(plot))
            .is_some_and(|(tile, site)| {
                tile.terrain == Terrain::Coast
                    && tile.wonder.as_ref() == Some(&site.kind)
                    && site.status == crate::production::ConstructionStatus::Complete
                    && crate::bridges::is_bridge(rules, &site.kind)
                    && matches!(site.layout, WonderLayout::Bridge { .. })
            })
    }

    pub fn land_edge(self, rules: &Ruleset, from: PlotId, to: PlotId) -> bool {
        match self {
            Self::Snapshot(o) => crate::bridges::observed_land_edge(rules, o, from, to),
            Self::Borrowed { game, actor, .. } => {
                crate::bridges::known_land_edge(rules, game, actor, from, to)
            }
        }
    }

    pub fn naval_passage(self, rules: &Ruleset, plot: PlotId) -> bool {
        if let Self::Snapshot(o) = self {
            return crate::canals::observed_naval_passage(rules, o, plot);
        }
        let Some(tile) = self.tile(plot) else {
            return false;
        };
        !self.visible(plot) && tile.district.is_some()
            || self
                .visible_or_owned_district(plot)
                .is_some_and(|district| {
                    crate::canals::is_canal(rules, &district.kind)
                        && crate::production::district_operational(district)
                })
            || tile
                .wonder
                .as_ref()
                .is_some_and(|kind| crate::canals::is_panama(rules, kind))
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
        if let Self::Snapshot(o) = self {
            return crate::canals::observed_naval_edge(o, from, to);
        }
        self.naval_ports(from)
            .is_none_or(|ports| ports.contains(&to))
            && self
                .naval_ports(to)
                .is_none_or(|ports| ports.contains(&from))
    }

    pub fn cliff(self, rules: &Ruleset, unit: &Unit, to: PlotId) -> bool {
        if let Self::Snapshot(o) = self {
            return crate::cliffs::observed_blocked(rules, o, UnitId(0), unit, to);
        }
        let Self::Borrowed { game, player, .. } = self else {
            unreachable!();
        };
        let from = unit.plot;
        let present = player
            .known_cliff_edges
            .get(&crate::cliffs::edge(from, to))
            .copied();
        if present != Some(true)
            || !rules
                .units
                .get(unit.kind.as_str())
                .is_some_and(|definition| definition.domain == Domain::Land)
            || crate::cliffs::can_scale(rules, unit)
        {
            return false;
        }
        let from_water = self.tile(from).is_some_and(query::is_water)
            && (unit.embarked || !self.deck(rules, from));
        let to_water = self.tile(to).is_some_and(query::is_water)
            && (unit.embarked || !self.land_edge(rules, from, to));
        CliffEdge { present }.blocks(from_water, to_water, || {
            crate::cliffs::harbor(game, unit.owner, from)
                || crate::cliffs::harbor(game, unit.owner, to)
        })
    }

    pub fn embark_facility(self, plot: PlotId) -> bool {
        match self {
            Self::Snapshot(o) => o.embark_facilities.contains(&plot),
            Self::Borrowed { game, .. } => {
                self.visible(plot)
                    && game
                        .board
                        .get(plot)
                        .is_some_and(|tile| super::embark_facility(game, tile))
            }
        }
    }

    pub fn capabilities(self, rules: &Ruleset, id: UnitId) -> Option<MovementCapabilities> {
        match self {
            Self::Snapshot(o) => o.unit_movement.get(&id).copied(),
            Self::Borrowed { game, .. } => query::movement_capabilities(rules, game, id),
        }
    }

    pub fn profile(self, rules: &Ruleset, id: UnitId) -> Option<MovementCostProfile> {
        match self {
            Self::Snapshot(o) => o.movement_cost_profiles.get(&id).copied(),
            Self::Borrowed { game, .. } => cost_profile(rules, game, id),
        }
    }

    pub fn full_movement(self, rules: &Ruleset, id: UnitId) -> Option<MovementPoints> {
        match self {
            Self::Snapshot(o) => o.owned_unit_stats.get(&id).map(|stats| stats.movement),
            Self::Borrowed { game, .. } => {
                query::unit_stats(rules, game, id).map(|stats| stats.movement)
            }
        }
    }

    pub fn owned_unit(self, id: UnitId) -> Option<&'a Unit> {
        let unit = match self {
            Self::Snapshot(o) => o
                .units
                .iter()
                .find(|(key, view)| *key == id && view.owner == o.player_id)?
                .1
                .owned
                .as_deref(),
            Self::Borrowed { game, .. } => game.units.get(id),
        }?;
        (unit.owner == self.actor()).then_some(unit)
    }

    pub fn escort(self, id: UnitId) -> Result<Option<tactics::EscortGroup<'a>>, &'static str> {
        let units = match self {
            Self::Snapshot(o) => {
                &o.domains
                    .tactics
                    .as_ref()
                    .ok_or("escort facts are unavailable")?
                    .units
            }
            Self::Borrowed { game, .. } => &game.systems.tactics.units,
        };
        tactics::escort_group_from(units, id)
    }

    pub fn at_war(self, other: PlayerId) -> bool {
        match self {
            Self::Snapshot(o) => o.known_players.get(&other).is_some_and(|p| p.at_war),
            Self::Borrowed { game, actor, .. } => query::at_war(game, actor, other),
        }
    }

    pub fn territorial_entry(
        self,
        rules: &Ruleset,
        unit: &Unit,
        caps: Option<&MovementCapabilities>,
        owner: Option<PlayerId>,
    ) -> bool {
        let Some(owner) = owner.filter(|owner| *owner != self.actor()) else {
            return true;
        };
        let (war, open) = match self {
            Self::Snapshot(o) => o
                .known_players
                .get(&owner)
                .map_or((true, false), |p| (p.at_war, p.open_borders)),
            Self::Borrowed { game, actor, .. } => (
                self.at_war(owner),
                crate::diplomacy::has_open_borders(rules, game, owner, actor),
            ),
        };
        let exempt = rules
            .units
            .get(unit.kind.as_str())
            .is_some_and(|d| ignores_closed_borders(&unit.kind, d.class))
            || unit.kind == "archaeologist" && caps.is_some_and(|c| c.archaeologist_borders);
        border_permission(false, war, open, exempt)
    }

    pub fn protected(self, tile: &Plot, plot: PlotId) -> bool {
        let Some(owner) = tile.owner.filter(|owner| *owner != self.actor()) else {
            return false;
        };
        match self {
            Self::Snapshot(o) => crate::fortifications::observed_protects(o, owner, plot),
            Self::Borrowed { game, .. } => {
                self.visible_or_owned_district(plot)
                    .is_some_and(|district| {
                        district
                            .fortification
                            .as_ref()
                            .is_some_and(|fort| fort.inner_hp > 0)
                            && game
                                .cities
                                .get(district.city)
                                .is_some_and(|city| city.owner == owner)
                    })
            }
        }
    }

    pub fn foreign_city(self, plot: PlotId, published: bool) -> bool {
        match self {
            Self::Snapshot(o) => o
                .cities
                .iter()
                .any(|(_, city)| city.plot == plot && city.owner != o.player_id),
            Self::Borrowed { game, actor, .. } => {
                if !self.visible(plot) {
                    return false;
                }
                if published
                    && let Some(knowledge) = game.systems.entity_knowledge.for_player(actor)
                {
                    return knowledge
                        .current_cities_at(plot)
                        .any(|(_, city)| city.owner != actor);
                }
                game.board
                    .get(plot)
                    .and_then(|tile| game.cities.get(tile.city?))
                    .is_some_and(|city| city.plot == plot && city.owner != actor)
            }
        }
    }

    pub fn visible_village(self, plot: PlotId) -> bool {
        match self {
            Self::Snapshot(o) => o
                .domains
                .npc
                .as_ref()
                .is_some_and(|npc| npc.visible_villages.contains(&plot)),
            Self::Borrowed { game, .. } => {
                self.visible(plot) && game.systems.npc.villages.contains(&plot)
            }
        }
    }

    pub fn visible_outpost(self, plot: PlotId) -> bool {
        match self {
            Self::Snapshot(o) => o
                .domains
                .npc
                .as_ref()
                .is_some_and(|npc| npc.visible_outposts.contains(&plot)),
            Self::Borrowed { game, .. } => {
                self.visible(plot) && game.world.camps.contains_key(&plot)
            }
        }
    }

    pub fn player_kind(self) -> PlayerKind {
        match self {
            Self::Snapshot(o) => o.player.kind,
            Self::Borrowed { player, .. } => player.kind,
        }
    }

    pub fn people_at(
        self,
        plot: PlotId,
        mut predicate: impl FnMut(GreatPersonOccupant) -> bool,
    ) -> bool {
        match self {
            Self::Snapshot(o) => o
                .great_person_occupants
                .iter()
                .copied()
                .filter(|person| person.plot == plot)
                .any(predicate),
            Self::Borrowed { game, .. } => {
                self.visible(plot)
                    && query::great_person_occupants(game, |at| at == plot).any(&mut predicate)
            }
        }
    }

    pub(crate) fn units_at_with_publication(
        self,
        rules: &Ruleset,
        plot: PlotId,
        published: bool,
        mut predicate: impl FnMut(Occupant<'a>) -> bool,
    ) -> bool {
        let Self::Borrowed {
            game,
            actor,
            player,
        } = self
        else {
            let Self::Snapshot(o) = self else {
                unreachable!();
            };
            return o
                .units
                .iter()
                .filter(|(_, view)| view.plot == plot)
                .any(|(id, view)| predicate(Occupant::snapshot(*id, view)));
        };
        let live = |id, unit: &'a Unit| Occupant {
            id,
            owner: unit.owner,
            kind: &unit.kind,
            hp: unit.hp,
            embarked: unit.embarked,
            grounded_at_airfield: game.systems.air.aircraft.contains_key(&id)
                && crate::air::grounded_at_airfield(rules, game, id, unit),
        };
        if player.units.iter().any(|&id| {
            game.units.get(id).is_some_and(|unit| {
                unit.owner == actor && unit.plot == plot && predicate(live(id, unit))
            })
        }) {
            return true;
        }
        if !self.visible(plot) {
            return false;
        }
        if published && let Some(knowledge) = game.systems.entity_knowledge.for_player(actor) {
            return knowledge.current_units_at(plot).any(|(id, unit)| {
                predicate(Occupant {
                    id,
                    owner: unit.owner,
                    kind: &unit.kind,
                    hp: unit.hp,
                    embarked: unit.embarked,
                    grounded_at_airfield: unit.grounded_at_airfield,
                })
            });
        }
        // Authored Game values can predate their first visibility publication.
        game.units.iter().any(|(id, unit)| {
            unit.owner != actor
                && unit.plot == plot
                && crate::visibility::unit_visible(rules, game, actor, id)
                && predicate(live(id, unit))
        })
    }

    pub fn movement_delta(self, owner: PlayerId, from: &Plot, to: &Plot) -> Option<i32> {
        match self {
            Self::Snapshot(o) => observed_movement_delta(o, owner, from, to),
            Self::Borrowed { game, .. } => {
                let bonus = |plot: &Plot| {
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
                };
                Some(if game.players.get(owner).is_some_and(|p| p.alive) {
                    bonus(to) - bonus(from)
                } else {
                    0
                })
            }
        }
    }

    pub(super) fn projects_zoc(
        self,
        occupant: Occupant<'_>,
        definition: &UnitDef,
        target: ZoneOfControlTarget,
    ) -> bool {
        match self {
            Self::Snapshot(o) => {
                let fact = o.zone_of_control_facts.get(&occupant.id);
                target.source_projects(
                    definition,
                    fact == Some(&ZoneOfControlFact::Suppression),
                    occupant.embarked,
                    || self.at_war(occupant.owner),
                    |religion| matches!(fact, Some(ZoneOfControlFact::OpposesReligions(opposed)) if opposed.contains(&religion)),
                )
            }
            Self::Borrowed { game, .. } => game.units.get(occupant.id).is_some_and(|unit| {
                target.source_projects(
                    definition,
                    unit.promotions.contains("suppression"),
                    occupant.embarked,
                    || self.at_war(occupant.owner),
                    |religion| religious_hostility(unit.religion, religion),
                )
            }),
        }
    }
}

/// Actor-scoped navigation for one owned unit. Construction and endpoint checks
/// borrow state. Non-local tunnel traversal is expanded on first step query.
pub(crate) struct Navigation<'a> {
    query: StepQuery<'a, 'a>,
    player: &'a Player,
    tunnels: std::cell::OnceCell<BTreeSet<PlotId>>,
}

impl<'a> Navigation<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        id: UnitId,
    ) -> Result<Self, &'static str> {
        let player = game.players.get(actor).ok_or("player does not exist")?;
        let facts = Facts::Borrowed {
            game,
            actor,
            player,
        };
        let unit = facts
            .owned_unit(id)
            .filter(|unit| unit.hp > 0)
            .ok_or("unit is not owned")?;
        if !crate::unit_orders::has_route_domain(rules, unit) {
            return Err("unit requires a domain-specific movement order");
        }
        if crate::trade::is_active_trader(game, id) {
            return Err("unit is not owned");
        }
        let query = StepQuery {
            rules,
            facts,
            geometry: game.board.geometry(),
            id,
            unit,
            group: facts.escort(id)?,
            published: true,
        };
        if !query.co_located(|id| facts.owned_unit(id)) {
            return Err("movement requires all escort members on the same tile");
        }
        Ok(Self {
            query,
            player,
            tunnels: std::cell::OnceCell::new(),
        })
    }

    pub(crate) fn with_published_sightings(mut self, published: bool) -> Self {
        self.query.published = published;
        self
    }

    fn tunnels(&self) -> &BTreeSet<PlotId> {
        self.tunnels.get_or_init(|| {
            let query = self.query;
            fact_tunnel_exits(
                query.facts,
                query.geometry,
                query.unit.plot,
                query.rules,
                query.id,
            )
        })
    }

    pub(crate) fn destinations(&self) -> Vec<PlotId> {
        let query = self.query;
        if query.unit.movement.is_empty() {
            return vec![];
        }
        let adjacent = query.geometry.neighbors(query.unit.plot);
        let tunnels = self.tunnels();
        adjacent
            .iter()
            .copied()
            .chain(tunnels.iter().copied().filter(|to| !adjacent.contains(to)))
            .filter(|&to| self.assess(to, false) != StepAssessment::Blocked)
            .collect()
    }

    pub(crate) fn accepts_step(&self, to: PlotId) -> bool {
        self.assess(to, false) != StepAssessment::Blocked
    }

    pub(crate) fn step(&self, to: PlotId) -> StepAssessment {
        self.assess(to, true)
    }

    fn assess(&self, to: PlotId, quote_remaining: bool) -> StepAssessment {
        let query = self.query;
        if query.unit.movement.is_empty()
            || query.geometry.hex(to).is_none()
            || query.unit.plot == to
        {
            return StepAssessment::Blocked;
        }
        query.assess(
            to,
            |id| query.facts.owned_unit(id),
            |test| {
                query
                    .facts
                    .units_at_with_publication(query.rules, to, query.published, test)
            },
            self.tunnels(),
            quote_remaining,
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
    use crate::{
        action_space,
        engine::Command,
        model::{Improvement, Plot},
        setup::GameConfig,
        visibility::{observe_with_rules, refresh_visibility},
    };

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
        game.board.river_edges.clear();
        game.board.cliff_edges.clear();
        let from = PlotId(game.board.width * 2 + 2);
        let to = PlotId(from.0 + 1);
        (rules, game, from, to)
    }

    fn unit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
        let id = game.units.insert(Unit {
            owner,
            kind: kind.into(),
            plot,
            hp: 100,
            movement: MovementPoints::from_whole(2),
            movement_start: Some(MovementPoints::from_whole(2)),
            ..Default::default()
        });
        game.players.get_mut(owner).unwrap().units.push(id);
        id
    }

    fn compare_mask(rules: &Ruleset, game: &Game, id: UnitId) {
        let navigation = Navigation::new(rules, game, ACTOR, id).unwrap();
        let observed = observe_with_rules(rules, game, ACTOR).unwrap();
        let mask = action_space::from_observation(rules, &observed);
        let view = crate::player_view::PlayerView::new(rules, game).unwrap();
        let destinations = view.move_unit_destinations(id);
        let suggestions = view.move_to_suggestions(id);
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
                "short route to {to:?}"
            );
        }
    }

    #[test]
    fn borrowed_navigation_discloses_current_border_access_before_contact() {
        let (rules, mut game, from, to) = fixture();
        let id = unit(&mut game, ACTOR, "warrior", from);
        game.board.get_mut(to).unwrap().owner = Some(OTHER);
        game.players
            .get_mut(OTHER)
            .unwrap()
            .civics
            .insert("early_empire".into());
        refresh_visibility(&rules, &mut game);
        let command = Command::MoveUnit { unit: id, to };

        for visible in [true, false] {
            let actor = game.players.get_mut(ACTOR).unwrap();
            actor.met.remove(&OTHER);
            if !visible {
                actor.visible.remove(&to);
            }
            assert_eq!(actor.known_plots[&to].owner, Some(OTHER));
            assert_eq!(actor.visible.contains(&to), visible);

            let view = crate::player_view::PlayerView::new(&rules, &game).unwrap();
            let observed = view.export().unwrap();
            assert_eq!(observed.known_players.contains_key(&OTHER), visible);
            assert_eq!(
                crate::action_space::from_observation(&rules, &observed).contains(&command),
                !visible
            );
            assert_eq!(view.action_space().unwrap().contains(&command), !visible);
            assert_eq!(view.allows(&command).unwrap(), !visible);
        }
    }

    #[test]
    fn borrowed_navigation_discloses_visible_stack_and_river_cost_only() {
        let (rules, mut game, from, to) = fixture();
        let id = unit(&mut game, ACTOR, "warrior", from);
        game.board.set_river(from, to, true);
        refresh_visibility(&rules, &mut game);
        let navigation = Navigation::new(&rules, &game, ACTOR, id).unwrap();
        assert_eq!(
            navigation.step(to),
            StepAssessment::Known {
                remaining: MovementPoints::ZERO
            }
        );
        compare_mask(&rules, &game, id);

        game.units.get_mut(id).unwrap().movement = MovementPoints::ONE;
        let navigation = Navigation::new(&rules, &game, ACTOR, id).unwrap();
        assert!(!navigation.accepts_step(to));
        compare_mask(&rules, &game, id);

        game.units.get_mut(id).unwrap().movement = MovementPoints::from_whole(2);
        unit(&mut game, ACTOR, "warrior", to);
        refresh_visibility(&rules, &mut game);
        let navigation = Navigation::new(&rules, &game, ACTOR, id).unwrap();
        assert!(!navigation.accepts_step(to));
        compare_mask(&rules, &game, id);
    }

    #[test]
    fn borrowed_navigation_resolves_disclosed_zone_of_control_and_ignores_hidden_units() {
        let (rules, mut game, from, to) = fixture();
        let id = unit(&mut game, ACTOR, "warrior", from);
        let hostile_plot = game
            .board
            .neighbors(to)
            .into_iter()
            .find(|&plot| game.board.distance(from, plot) == Some(1) && plot != from)
            .unwrap();
        unit(&mut game, OTHER, "warrior", hostile_plot);
        game.diplomacy.relation_mut(ACTOR, OTHER).at_war = true;
        refresh_visibility(&rules, &mut game);
        let view = crate::player_view::PlayerView::new(&rules, &game).unwrap();
        assert!(view.is_visible(hostile_plot));
        assert_eq!(view.move_unit_remaining(id, to), Some(MovementPoints::ZERO));
        game.players
            .get_mut(ACTOR)
            .unwrap()
            .visible
            .remove(&hostile_plot);
        let view = crate::player_view::PlayerView::new(&rules, &game).unwrap();
        assert_eq!(view.move_unit_remaining(id, to), Some(MovementPoints::ONE));

        game.players.get_mut(ACTOR).unwrap().visible.remove(&to);
        unit(&mut game, OTHER, "warrior", to);
        game.board.get_mut(to).unwrap().terrain = Terrain::Mountain;
        let view = crate::player_view::PlayerView::new(&rules, &game).unwrap();
        let order = Command::MoveUnit { unit: id, to };
        assert!(view.allows(&order).unwrap());
        assert_eq!(view.move_unit_remaining(id, to), None);
    }

    #[test]
    fn move_to_admits_charted_endpoints_without_movement_or_local_suggestions() {
        let (rules, mut game, from, to) = fixture();
        let id = unit(&mut game, ACTOR, "warrior", from);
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

    #[test]
    fn remembered_tunnel_exits_use_strict_cost_and_live_visibility() {
        let (rules, mut game, from, _) = fixture();
        let portal_from = PlotId(from.0 + 1);
        let portal_to = PlotId(from.0 + 2);
        let to = PlotId(from.0 + 3);
        let id = unit(&mut game, ACTOR, "warrior", from);
        for (plot, kind) in [(portal_from, "mountain_tunnel"), (portal_to, "qhapaq_nan")] {
            *game.board.get_mut(plot).unwrap() = Plot {
                terrain: Terrain::Mountain,
                improvement: Some(Improvement {
                    kind: kind.into(),
                    pillaged: false,
                }),
                ..Default::default()
            };
        }
        refresh_visibility(&rules, &mut game);
        let player = game.players.get_mut(ACTOR).unwrap();
        for plot in [portal_from, portal_to, to] {
            player
                .known_plots
                .insert(plot, game.board.get(plot).unwrap().clone());
            player.visible.insert(plot);
        }
        let navigation = Navigation::new(&rules, &game, ACTOR, id).unwrap();
        assert!(navigation.accepts_step(to));
        assert!(navigation.destinations().contains(&to));
        compare_mask(&rules, &game, id);

        game.units.get_mut(id).unwrap().movement = MovementPoints::ONE;
        let navigation = Navigation::new(&rules, &game, ACTOR, id).unwrap();
        assert!(!navigation.accepts_step(to));
        compare_mask(&rules, &game, id);
    }
}
