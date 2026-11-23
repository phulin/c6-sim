//! Disclosure-based admission for defensive strikes and civilian capture.
use super::{
    capturable_civilian_kind,
    combat_assessment::Disclosed,
    military, military_kind,
    observation::{attack_discovery::visit_plot_ranges, local_units::LocalUnits},
};
use crate::{
    action_space::{self, Availability},
    fortifications::{self, FortifiedSiteId},
    geography::{self, Sight},
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Plot, Terrain, Unit},
    query,
    rules::{Domain, Ruleset, UnitClass},
    visibility::{Observation, UnitView, intelligence::PublicUnit},
};

/// Availability of a defensive strike or civilian capture against a current contact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TacticalAvailability {
    Unconfirmed,
    Conditional,
}

impl TacticalAvailability {
    pub(super) fn advertised(self) -> Availability {
        match self {
            Self::Conditional => Availability::Conditional {
                reason: "Target access, concealed defenders, line of sight or private target abilities may prevent this order".into(),
            },
            Self::Unconfirmed => Availability::Unconfirmed {
                reason: "Ranged line of sight needs current tile knowledge".into(),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TacticalTarget {
    pub target: UnitId,
    pub availability: TacticalAvailability,
}

#[derive(Clone, Copy)]
pub(super) struct Contact<'a> {
    owner: PlayerId,
    plot: PlotId,
    kind: &'a str,
    embarked: bool,
    patrolling: bool,
}

impl<'a> From<&'a UnitView> for Contact<'a> {
    fn from(unit: &'a UnitView) -> Self {
        Self {
            owner: unit.owner,
            plot: unit.plot,
            kind: &unit.kind,
            embarked: unit.embarked,
            patrolling: unit.patrolling,
        }
    }
}

impl<'a> From<&'a PublicUnit> for Contact<'a> {
    fn from(unit: &'a PublicUnit) -> Self {
        Self {
            owner: unit.owner,
            plot: unit.plot,
            kind: &unit.kind,
            embarked: unit.embarked,
            patrolling: unit.patrolling,
        }
    }
}

#[derive(Clone, Copy)]
enum Knowledge<'a> {
    Observed(&'a Observation, &'a LocalUnits<'a>),
    Borrowed {
        game: &'a Game,
        actor: PlayerId,
        disclosed: Disclosed<'a>,
    },
}

impl<'a> Knowledge<'a> {
    fn actor(self) -> PlayerId {
        match self {
            Self::Observed(o, _) => o.player_id,
            Self::Borrowed { actor, .. } => actor,
        }
    }

    fn at_war(self, owner: PlayerId) -> bool {
        match self {
            Self::Observed(o, _) => o.known_players.get(&owner).is_some_and(|p| p.at_war),
            Self::Borrowed { game, actor, .. } => query::at_war(game, actor, owner),
        }
    }

    fn distance(self, from: PlotId, to: PlotId) -> Option<u32> {
        match self {
            Self::Observed(o, _) => action_space::distance(o, from, to),
            Self::Borrowed { game, .. } => game.board.distance(from, to),
        }
    }

    fn tile(self, plot: PlotId) -> Option<&'a Plot> {
        match self {
            Self::Observed(o, _) => o.known_tiles.get(&plot),
            Self::Borrowed { disclosed, .. } => disclosed.tile(plot),
        }
    }

    fn deck(self, rules: &Ruleset, plot: PlotId) -> bool {
        match self {
            Self::Observed(o, _) => crate::bridges::observed_deck(rules, o, plot),
            Self::Borrowed { disclosed, .. } => disclosed.deck(rules, plot),
        }
    }

    fn land_edge(self, rules: &Ruleset, from: PlotId, to: PlotId) -> bool {
        match self {
            Self::Observed(o, _) => crate::bridges::observed_land_edge(rules, o, from, to),
            Self::Borrowed { disclosed, .. } => disclosed.land_edge(rules, from, to),
        }
    }

    fn cliff(self, rules: &Ruleset, id: UnitId, unit: &Unit, to: PlotId) -> bool {
        match self {
            Self::Observed(o, _) => crate::cliffs::observed_blocked(rules, o, id, unit, to),
            Self::Borrowed { disclosed, .. } => disclosed.cliff(
                rules,
                unit,
                to,
                || disclosed.deck(rules, unit.plot),
                || disclosed.land_edge(rules, unit.plot, to),
            ),
        }
    }

    fn naval_passage(self, rules: &Ruleset, plot: PlotId) -> bool {
        match self {
            Self::Observed(o, _) => crate::canals::observed_naval_passage(rules, o, plot),
            Self::Borrowed { disclosed, .. } => disclosed.naval_passage(rules, plot),
        }
    }

    fn naval_edge(self, from: PlotId, to: PlotId) -> bool {
        match self {
            Self::Observed(o, _) => crate::canals::observed_naval_edge(o, from, to),
            Self::Borrowed { disclosed, .. } => disclosed.naval_edge(from, to),
        }
    }

    fn protects(self, owner: PlayerId, plot: PlotId) -> bool {
        match self {
            Self::Observed(o, _) => fortifications::observed_protects(o, owner, plot),
            Self::Borrowed { disclosed, .. } => disclosed.protects(owner, plot),
        }
    }

    fn protected_patrol(self, plot: PlotId) -> bool {
        match self {
            Self::Observed(o, _) => crate::air::protected_patrol_observed(o, plot),
            Self::Borrowed { disclosed, .. } => disclosed.protected_patrol(plot),
        }
    }

    fn line_of_sight(self, from: PlotId, to: PlotId) -> Sight {
        match self {
            Self::Observed(o, _) => geography::observed_line_of_sight(o, from, to),
            Self::Borrowed { game, actor, .. } => {
                geography::actor_line_of_sight(game, actor, from, to)
            }
        }
    }

    fn any_occupant(
        self,
        plot: PlotId,
        mut check: impl FnMut(UnitId, PlayerId, &str, bool) -> bool,
    ) -> bool {
        match self {
            Self::Observed(_, units) => units.at(plot).iter().any(|(id, unit)| {
                unit.plot == plot && check(*id, unit.owner, &unit.kind, unit.embarked)
            }),
            Self::Borrowed {
                game,
                actor,
                disclosed,
            } => {
                disclosed
                    .entities
                    .current_units_at(plot)
                    .any(|(id, unit)| check(id, unit.owner, &unit.kind, unit.embarked))
                    || game.players.get(actor).is_some_and(|player| {
                        player.units.iter().any(|&id| {
                            game.units.get(id).is_some_and(|unit| {
                                unit.owner == actor
                                    && unit.plot == plot
                                    && check(id, unit.owner, &unit.kind, unit.embarked)
                            })
                        })
                    })
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Strike<'a> {
    rules: &'a Ruleset,
    knowledge: Knowledge<'a>,
    origin: PlotId,
}

impl<'a> Strike<'a> {
    pub(super) fn observed(
        rules: &'a Ruleset,
        o: &'a Observation,
        units: &'a LocalUnits<'a>,
        origin: PlotId,
    ) -> Option<Self> {
        Self::ready(rules, Knowledge::Observed(o, units), origin)
    }

    fn ready(rules: &'a Ruleset, knowledge: Knowledge<'a>, origin: PlotId) -> Option<Self> {
        let hostile_at_origin = match knowledge {
            Knowledge::Observed(_, _) => {
                knowledge.any_occupant(origin, |_, owner, _, _| knowledge.at_war(owner))
            }
            Knowledge::Borrowed { disclosed, .. } => disclosed
                .entities
                .current_units_at(origin)
                .any(|(_, unit)| knowledge.at_war(unit.owner)),
        };
        (!hostile_at_origin).then_some(Self {
            rules,
            knowledge,
            origin,
        })
    }

    pub(super) fn target(self, unit: Contact<'_>) -> Option<TacticalAvailability> {
        let knowledge = self.knowledge;
        if !knowledge.at_war(unit.owner)
            || !knowledge
                .distance(self.origin, unit.plot)
                .is_some_and(|n| n <= 2)
            || !military_kind(self.rules, unit.kind)
            || knowledge.protects(unit.owner, unit.plot)
            || (self.rules.units[unit.kind].domain == Domain::Air
                && (!unit.patrolling || knowledge.protected_patrol(unit.plot)))
        {
            return None;
        }
        match knowledge.line_of_sight(self.origin, unit.plot) {
            Sight::Clear => Some(TacticalAvailability::Conditional),
            Sight::Unconfirmed => Some(TacticalAvailability::Unconfirmed),
            Sight::Blocked => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Capture<'a> {
    rules: &'a Ruleset,
    knowledge: Knowledge<'a>,
    id: UnitId,
    unit: &'a Unit,
    domain: Domain,
}

impl<'a> Capture<'a> {
    pub(super) fn observed(
        rules: &'a Ruleset,
        o: &'a Observation,
        units: &'a LocalUnits<'a>,
        id: UnitId,
        unit: &'a Unit,
    ) -> Option<Self> {
        Self::ready(rules, Knowledge::Observed(o, units), id, unit)
    }

    fn ready(
        rules: &'a Ruleset,
        knowledge: Knowledge<'a>,
        id: UnitId,
        unit: &'a Unit,
    ) -> Option<Self> {
        (unit.owner == knowledge.actor()
            && unit.hp > 0
            && !unit.movement.is_empty()
            && military(rules, unit))
        .then_some(Self {
            rules,
            knowledge,
            id,
            unit,
            domain: rules.units.get(unit.kind.as_str())?.domain,
        })
    }

    pub(super) fn target(self, enemy: Contact<'_>) -> bool {
        let Self {
            rules,
            knowledge,
            id,
            unit,
            domain,
        } = self;
        let plot = enemy.plot;
        if !knowledge.at_war(enemy.owner)
            || !capturable_civilian_kind(rules, enemy.kind)
            || !knowledge.distance(unit.plot, plot).is_some_and(|n| n <= 1)
            || !self.reaches(plot, domain)
        {
            return false;
        }
        let enemy_deck = knowledge.deck(rules, plot);
        let same_surface = |kind: &str, embarked| {
            !enemy_deck
                || crate::bridges::deck_unit(rules, kind, embarked)
                    == crate::bridges::deck_unit(rules, enemy.kind, enemy.embarked)
        };
        same_surface(&unit.kind, unit.embarked)
            && !knowledge.cliff(rules, id, unit, plot)
            && !knowledge.any_occupant(plot, |other, owner, kind, embarked| {
                other != id
                    && (military_kind(rules, kind)
                        || owner == knowledge.actor()
                            && rules
                                .units
                                .get(kind)
                                .is_some_and(|d| d.class == UnitClass::Civilian))
                    && same_surface(kind, embarked)
            })
    }

    fn reaches(self, plot: PlotId, domain: Domain) -> bool {
        let Self {
            rules,
            knowledge,
            unit,
            ..
        } = self;
        let Some(tile) = knowledge
            .tile(plot)
            .filter(|t| t.city.is_none() && t.terrain != Terrain::Mountain)
        else {
            return false;
        };
        let water = matches!(tile.terrain, Terrain::Coast | Terrain::Ocean);
        match domain {
            Domain::Sea => {
                (water || knowledge.naval_passage(rules, plot))
                    && knowledge.naval_edge(unit.plot, plot)
            }
            Domain::Land => {
                let from = unit.plot;
                let land_edge = || knowledge.land_edge(rules, from, plot);
                (!knowledge.deck(rules, from) || from == plot || land_edge())
                    && (!water || land_edge() || from == plot && knowledge.deck(rules, plot))
            }
            _ => false,
        }
    }
}

pub(crate) struct Borrowed<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    disclosed: Disclosed<'a>,
}

impl<'a> Borrowed<'a> {
    pub(crate) fn new(rules: &'a Ruleset, game: &'a Game, actor: PlayerId) -> Option<Self> {
        Self::with_entities(
            rules,
            game,
            actor,
            game.systems.entity_knowledge.for_player(actor)?,
        )
    }

    pub(crate) fn with_entities(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        entities: &'a crate::visibility::intelligence::PlayerEntityKnowledge,
    ) -> Option<Self> {
        let disclosed = Disclosed::with_entities(game, actor, entities)?;
        Some(Self {
            rules,
            game,
            actor,
            disclosed,
        })
    }

    fn knowledge(&self) -> Knowledge<'a> {
        Knowledge::Borrowed {
            game: self.game,
            actor: self.actor,
            disclosed: self.disclosed,
        }
    }

    fn strike(&self, site: FortifiedSiteId) -> Option<Strike<'a>> {
        let city = match site {
            FortifiedSiteId::City(id) => id,
            FortifiedSiteId::District(id) => self.game.districts.get(id)?.city,
        };
        self.game
            .cities
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        let extra_shots = match site {
            FortifiedSiteId::City(id) => crate::diplomacy::extra_city_ranged_attacks(self.game, id),
            FortifiedSiteId::District(_) => 0,
        };
        let site = fortifications::site(self.rules, self.game, site)?;
        (site.completed
            && site.inner_hp > 0
            && site.remaining > 0
            && site.shots_used <= extra_shots)
            .then(|| Strike::ready(self.rules, self.knowledge(), site.plot))
            .flatten()
    }

    fn capture(&self, id: UnitId) -> Option<Capture<'a>> {
        let unit = self.game.units.get(id)?;
        (!super::is_escorted(self.game, id))
            .then(|| Capture::ready(self.rules, self.knowledge(), id, unit))
            .flatten()
    }

    pub(crate) fn strike_availability(
        &self,
        site: FortifiedSiteId,
        target: UnitId,
    ) -> Option<TacticalAvailability> {
        let target = self.disclosed.entities.units.current(target)?;
        self.strike(site)?.target(target.into())
    }

    pub(crate) fn allows_capture(&self, unit: UnitId, target: UnitId) -> bool {
        self.disclosed
            .entities
            .units
            .current(target)
            .is_some_and(|target| {
                self.capture(unit)
                    .is_some_and(|capture| capture.target(target.into()))
            })
    }

    pub(crate) fn strike_options(&self, site: FortifiedSiteId) -> Vec<TacticalTarget> {
        let Some(strike) = self.strike(site) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        self.nearby(strike.origin, 2, |target, unit| {
            if let Some(availability) = strike.target(unit.into()) {
                out.push(TacticalTarget {
                    target,
                    availability,
                });
            }
        });
        out.sort_unstable_by_key(|entry| (entry.availability, entry.target));
        out
    }

    pub(crate) fn capture_options(&self, unit: UnitId) -> Vec<TacticalTarget> {
        let Some(capture) = self.capture(unit) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        self.nearby(capture.unit.plot, 1, |target, unit| {
            if capture.target(unit.into()) {
                out.push(TacticalTarget {
                    target,
                    availability: TacticalAvailability::Conditional,
                });
            }
        });
        out.sort_unstable_by_key(|entry| entry.target);
        out
    }

    fn nearby(&self, from: PlotId, range: u32, mut visit: impl FnMut(UnitId, &PublicUnit)) {
        let board = &self.game.board;
        visit_plot_ranges(
            board.width,
            board.height,
            board.wrap_x,
            from,
            range,
            |start, end| {
                for (id, unit) in self.disclosed.entities.units.current_in_plots(start, end) {
                    visit(id, unit);
                }
            },
        );
    }
}
