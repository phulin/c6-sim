//! Civilization choices derived from owner facts and public observations.
use super::super::actions::{self, Infrastructure, Rush};
use super::*;
use crate::{
    action_space::{ActionFamily, Availability, Family},
    hex::HexGeometry,
    visibility::{self, Observation as PlayerObservation, intelligence::PlayerEntityKnowledge},
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Observation {
    /// The observer's Comandante identities; the global unused pool stays private.
    pub generals: BTreeMap<UnitId, Comandante>,
    pub visible_barbarians: BTreeSet<UnitId>,
    /// War is an own diplomatic fact, restricted here to already known owners.
    pub hostile_owners: BTreeSet<PlayerId>,
}

pub fn observe(g: &Game, actor: PlayerId) -> Observation {
    let Some(p) = g.players.get(actor) else {
        return Observation::default();
    };
    let known_owners: BTreeSet<_> = p
        .met
        .iter()
        .copied()
        .chain(p.known_plots.values().filter_map(|t| t.owner))
        .collect();
    Observation {
        generals: g
            .systems
            .civilization
            .generals
            .iter()
            .filter(|(id, _)| g.units.get(**id).is_some_and(|u| u.owner == actor))
            .map(|(id, general)| (*id, general.identity))
            .collect(),
        visible_barbarians: g
            .units
            .iter()
            .filter(|(_, u)| {
                p.visible.contains(&u.plot)
                    && g.players
                        .get(u.owner)
                        .is_some_and(|owner| owner.kind == PlayerKind::Barbarian)
            })
            .map(|(id, _)| id)
            .collect(),
        hostile_owners: known_owners
            .into_iter()
            .filter(|owner| crate::systems::is_at_war(g, actor, *owner))
            .collect(),
    }
}

#[derive(Clone, Copy)]
enum Facts<'a> {
    Observed(&'a PlayerObservation, &'a Observation),
    Borrowed {
        game: &'a Game,
        player: &'a Player,
        knowledge: Option<&'a PlayerEntityKnowledge>,
    },
}

impl<'a> Facts<'a> {
    fn player(self) -> &'a Player {
        match self {
            Self::Observed(o, _) => &o.player,
            Self::Borrowed { player, .. } => player,
        }
    }

    fn visible(self, plot: PlotId) -> bool {
        match self {
            Self::Observed(o, _) => o.visible.contains(&plot),
            Self::Borrowed { player, .. } => player.visible.contains(&plot),
        }
    }

    fn known_tile(self, plot: PlotId) -> Option<&'a Plot> {
        match self {
            Self::Observed(o, _) => o.known_tiles.get(&plot),
            Self::Borrowed { player, .. } => player.known_plots.get(&plot),
        }
    }

    fn owned_unit(self, actor: PlayerId, id: UnitId) -> Option<&'a Unit> {
        match self {
            Self::Observed(o, _) => {
                let index = o.units.binary_search_by_key(&id, |(id, _)| *id).ok()?;
                o.units[index].1.owned.as_deref()
            }
            Self::Borrowed { game, .. } => game.units.get(id),
        }
        .filter(|unit| unit.owner == actor)
    }

    fn owned_city(self, actor: PlayerId, id: CityId) -> Option<&'a City> {
        match self {
            Self::Observed(o, _) => {
                let index = o.cities.binary_search_by_key(&id, |(id, _)| *id).ok()?;
                o.cities[index].1.owned.as_ref()
            }
            Self::Borrowed { game, .. } => game.cities.get(id),
        }
        .filter(|city| city.owner == actor)
    }

    fn owned_unit_ids(self) -> Vec<UnitId> {
        match self {
            Self::Observed(o, _) => o
                .units
                .iter()
                .filter_map(|(id, unit)| unit.owned.as_ref().map(|_| *id))
                .collect(),
            Self::Borrowed { player, .. } => sorted_ids(&player.units),
        }
    }

    fn owned_city_ids(self) -> Vec<CityId> {
        match self {
            Self::Observed(o, _) => o
                .cities
                .iter()
                .filter_map(|(id, city)| city.owned.as_ref().map(|_| *id))
                .collect(),
            Self::Borrowed { player, .. } => sorted_ids(&player.cities),
        }
    }

    fn general(self, id: UnitId) -> Option<Comandante> {
        match self {
            Self::Observed(_, facts) => facts.generals.get(&id).copied(),
            Self::Borrowed { game, .. } => game
                .systems
                .civilization
                .generals
                .get(&id)
                .map(|general| general.identity),
        }
    }

    fn planting_site(self, actor: PlayerId, unit: UnitId) -> bool {
        match self {
            Self::Observed(o, _) => o
                .domains
                .planting_sites
                .as_ref()
                .is_some_and(|ids| ids.contains(&unit)),
            Self::Borrowed { game, .. } => {
                crate::vegetation::planting_ready_site(game, actor, unit)
            }
        }
    }

    fn known_wonder(self, actor: PlayerId, plot: PlotId) -> bool {
        match self {
            Self::Observed(o, _) => {
                o.geography
                    .wonders
                    .values()
                    .any(|w| w.tiles.contains(&plot))
                    || o.construction
                        .as_ref()
                        .is_some_and(|facts| facts.wonder_sites.contains_key(&plot))
            }
            Self::Borrowed { game, player, .. } => {
                let geography = &game.systems.geography;
                let natural = player.discovered.contains(&plot)
                    && geography.knowledge.get(&actor).is_some_and(|known| {
                        known.wonders.iter().any(|id| {
                            geography
                                .wonders
                                .get(id)
                                .is_some_and(|w| w.tiles.contains(&plot))
                        })
                    });
                natural
                    || game.world.wonder_sites.get(&plot).is_some_and(|site| {
                        self.visible(plot)
                            || game
                                .cities
                                .get(site.city)
                                .is_some_and(|city| city.owner == actor)
                    })
            }
        }
    }

    fn open_borders(self, rules: &Ruleset, actor: PlayerId, owner: PlayerId) -> bool {
        match self {
            Self::Observed(o, _) => o
                .known_players
                .get(&owner)
                .is_some_and(|p| p.open_borders && !p.at_war),
            // The caller has established visible borders on the candidate tile.
            Self::Borrowed { game, .. } => visibility::known_player(rules, game, actor, owner)
                .is_some_and(|p| p.open_borders && !p.at_war),
        }
    }

    fn has_adjacent_barbarian(
        self,
        rules: &Ruleset,
        actor: PlayerId,
        geometry: HexGeometry,
        plot: PlotId,
    ) -> bool {
        let is_adjacent = |other| geometry.distance(plot, other).is_some_and(|d| d <= 1);
        match self {
            Self::Observed(o, facts) => o
                .units
                .iter()
                .any(|(id, unit)| facts.visible_barbarians.contains(id) && is_adjacent(unit.plot)),
            Self::Borrowed {
                game, knowledge, ..
            } => {
                let barbarian = |owner| {
                    game.players
                        .get(owner)
                        .is_some_and(|player| player.kind == PlayerKind::Barbarian)
                };
                if let Some(knowledge) = knowledge {
                    let mut neighbors = [PlotId(0); 6];
                    return std::iter::once(plot)
                        .chain(
                            geometry
                                .neighbors_into(plot, &mut neighbors)
                                .iter()
                                .copied(),
                        )
                        .filter(|&plot| self.visible(plot))
                        .any(|plot| {
                            knowledge
                                .current_units_at(plot)
                                .any(|(_, unit)| barbarian(unit.owner))
                        });
                }
                // Authored games may have changed since their latest publication.
                game.units.iter().any(|(id, unit)| {
                    is_adjacent(unit.plot)
                        && self.visible(unit.plot)
                        && barbarian(unit.owner)
                        && visibility::unit_visible(rules, game, actor, id)
                })
            }
        }
    }
}

fn sorted_ids<Id: Copy + Ord>(ids: &[Id]) -> Vec<Id> {
    let mut ordered = ids.to_vec();
    ordered.sort_unstable();
    ordered
}

#[derive(Clone, Copy)]
pub(crate) struct Choices<'a> {
    rules: &'a Ruleset,
    actor: PlayerId,
    facts: Facts<'a>,
    geometry: HexGeometry,
}

impl<'a> Choices<'a> {
    pub(crate) fn borrowed(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
        published: bool,
    ) -> Self {
        Self {
            rules,
            actor,
            facts: Facts::Borrowed {
                game,
                player,
                knowledge: published
                    .then(|| game.systems.entity_knowledge.for_player(actor))
                    .flatten(),
            },
            geometry: game.board.geometry(),
        }
    }

    pub(crate) fn allows(self, command: &Command) -> bool {
        let id = command.unit();
        let Some(unit) = self.ready_unit(id) else {
            return false;
        };
        match *command {
            Command::RetireGeneral { target, .. } => {
                self.facts.general(id).is_some_and(|general| {
                    match (general.needs_target(), target) {
                        (true, Some(target)) => self.retirement_target(unit, target),
                        (false, None) => true,
                        _ => false,
                    }
                })
            }
            Command::ConvertBarbarians { .. } => self.can_convert(unit),
            Command::RushDistrict { city, .. } => self.rush(unit, city) == Some(Rush::District),
            Command::RushWonder { city, .. } => self.rush(unit, city) == Some(Rush::Wonder),
            Command::PlantWoods { .. } => self.can_plant(id, unit),
            Command::CreateInfrastructure { ref kind, plot, .. } => {
                self.infrastructure(unit).is_some_and(|infrastructure| {
                    infrastructure.key() == kind
                        && self
                            .infrastructure_site(unit, infrastructure, plot)
                            .is_some()
                })
            }
        }
    }

    pub(crate) fn unit_options(self, id: UnitId) -> Vec<Family> {
        self.local_options(id).families()
    }

    /// Owned units whose type and current readiness can support a Civilization action.
    pub(crate) fn optional_unit_ids(self) -> impl Iterator<Item = UnitId> + 'a {
        self.facts.owned_unit_ids().into_iter().filter(move |&id| {
            self.ready_unit(id).is_some_and(|unit| {
                self.facts.general(id).is_some()
                    || actions::charged_builder(unit)
                    || actions::can_convert(self.rules, self.facts.player(), unit)
                    || self.infrastructure(unit).is_some()
            })
        })
    }

    pub(crate) fn local_options(self, id: UnitId) -> Options {
        let mut options = Options::default();
        self.add_unit_options(id, &mut options);
        options
    }

    pub(crate) fn city_options(self, id: CityId) -> Vec<Family> {
        let mut options = Options::default();
        if let Some(city) = self.facts.owned_city(self.actor, id)
            && let Some(rush) = self.rush_production(city)
        {
            for unit in self.facts.owned_unit_ids() {
                if self
                    .ready_unit(unit)
                    .is_some_and(|u| builder_in_territory(u, city))
                {
                    options.known.push(rush.command(unit, id));
                }
            }
        }
        options.families()
    }

    fn add_unit_options(self, id: UnitId, options: &mut Options) {
        let Some(unit) = self.ready_unit(id) else {
            return;
        };
        if let Some(general) = self.facts.general(id) {
            if general.needs_target() {
                for target in self.facts.owned_unit_ids() {
                    if self.retirement_target(unit, target) {
                        options.known.push(Command::RetireGeneral {
                            unit: id,
                            target: Some(target),
                        });
                    }
                }
            } else {
                options.known.push(Command::RetireGeneral {
                    unit: id,
                    target: None,
                });
            }
        }
        if self.can_convert(unit) {
            options.known.push(Command::ConvertBarbarians { unit: id });
        }
        if actions::charged_builder(unit) {
            for city in self.facts.owned_city_ids() {
                if let Some(rush) = self.rush(unit, city) {
                    options.known.push(rush.command(id, city));
                }
            }
            if self.can_plant(id, unit) {
                options.known.push(Command::PlantWoods { unit: id });
            }
        }
        if let Some(infrastructure) = self.infrastructure(unit) {
            let mut neighbors = [PlotId(0); 6];
            let plots = if infrastructure == Infrastructure::QhapaqNan {
                self.geometry.neighbors_into(unit.plot, &mut neighbors)
            } else {
                std::slice::from_ref(&unit.plot)
            };
            for &plot in plots {
                if let Some(placement) = self.infrastructure_site(unit, infrastructure, plot) {
                    let commands = match placement {
                        Placement::Known => &mut options.known,
                        Placement::Conditional => &mut options.conditional,
                    };
                    commands.push(Command::CreateInfrastructure {
                        unit: id,
                        kind: infrastructure.key().into(),
                        plot,
                    });
                }
            }
        }
    }

    fn ready_unit(self, id: UnitId) -> Option<&'a Unit> {
        self.facts
            .owned_unit(self.actor, id)
            .filter(|unit| actions::ready(self.actor, unit))
    }

    fn retirement_target(self, unit: &Unit, target: UnitId) -> bool {
        self.facts
            .owned_unit(self.actor, target)
            .is_some_and(|target| {
                self.geometry
                    .distance(unit.plot, target.plot)
                    .is_some_and(|d| d <= 2)
                    && retirement_combat_unit(self.rules, target)
            })
    }

    fn can_convert(self, unit: &Unit) -> bool {
        actions::can_convert(self.rules, self.facts.player(), unit)
            && self
                .facts
                .has_adjacent_barbarian(self.rules, self.actor, self.geometry, unit.plot)
    }

    fn rush(self, unit: &Unit, city: CityId) -> Option<Rush> {
        let city = self.facts.owned_city(self.actor, city)?;
        builder_in_territory(unit, city)
            .then(|| self.rush_production(city))
            .flatten()
    }

    fn rush_production(self, city: &City) -> Option<Rush> {
        Rush::for_production(self.rules, self.facts.player(), city.production.as_ref()?)
    }

    fn can_plant(self, id: UnitId, unit: &Unit) -> bool {
        self.facts.known_tile(unit.plot).is_some_and(|tile| {
            crate::vegetation::planting(
                self.rules,
                self.actor,
                self.facts.player(),
                unit,
                tile,
                tile.resource.as_deref(),
                self.facts.planting_site(self.actor, id),
            )
            .is_ok()
        })
    }

    fn infrastructure(self, unit: &Unit) -> Option<Infrastructure> {
        (unit.charges > 0)
            .then(|| Infrastructure::for_unit(self.rules, self.facts.player(), unit))
            .flatten()
    }

    fn infrastructure_site(
        self,
        unit: &Unit,
        kind: Infrastructure,
        plot: PlotId,
    ) -> Option<Placement> {
        let in_range = if kind == Infrastructure::QhapaqNan {
            self.geometry.distance(unit.plot, plot) == Some(1)
        } else {
            unit.plot == plot
        };
        if !in_range || self.facts.known_wonder(self.actor, plot) {
            return None;
        }
        let tile = self.facts.known_tile(plot);
        if !self.facts.visible(plot) {
            // A remembered tile cannot establish its current occupancy or ownership.
            return tile
                .is_none_or(|t| kind.supports(t.terrain))
                .then_some(Placement::Conditional);
        }
        let tile = tile.filter(|t| actions::empty(t) && kind.supports(t.terrain))?;
        if kind != Infrastructure::Feitoria {
            return Some(Placement::Known);
        }
        let borders = tile
            .owner
            .filter(|&owner| owner != self.actor)
            .is_some_and(|owner| self.facts.open_borders(self.rules, self.actor, owner));
        if !borders {
            return None;
        }
        let mut neighbors = [PlotId(0); 6];
        let adjacent = self.geometry.neighbors_into(plot, &mut neighbors);
        if adjacent.iter().any(|&id| !self.facts.visible(id)) {
            return Some(Placement::Conditional);
        }
        actions::feitoria_site(
            self.rules,
            self.actor,
            tile,
            adjacent.iter().filter_map(|&id| self.facts.known_tile(id)),
            borders,
        )
        .then_some(Placement::Known)
    }
}

fn builder_in_territory(unit: &Unit, city: &City) -> bool {
    actions::charged_builder(unit) && city.territory.contains(&unit.plot)
}

enum Placement {
    Known,
    Conditional,
}

#[derive(Default)]
pub(crate) struct Options {
    known: Vec<Command>,
    conditional: Vec<Command>,
}

impl Options {
    pub(crate) fn into_buckets(self) -> [Vec<Command>; 2] {
        [self.known, self.conditional]
    }

    fn families(self) -> Vec<Family> {
        self.into_buckets()
            .into_iter()
            .zip([
                Availability::Known,
                Availability::Conditional {
                    reason: "Infrastructure depends on target facts outside current visibility"
                        .into(),
                },
            ])
            .filter(|(commands, _)| !commands.is_empty())
            .map(|(commands, availability)| Family {
                availability,
                resolves: Vec::new(),
                choices: ActionFamily::Civilization(commands),
            })
            .collect()
    }
}

/// Derive choices from a named export without reconstructing the Game.
pub fn action_options(rules: &Ruleset, o: &PlayerObservation) -> Vec<Family> {
    let Some(facts) = o.domains.civilization.as_ref().filter(|_| o.player.alive) else {
        return Vec::new();
    };
    let Some(geometry) = HexGeometry::new(o.width, o.height, o.wrap_x) else {
        return Vec::new();
    };
    let choices = Choices {
        rules,
        actor: o.player_id,
        facts: Facts::Observed(o, facts),
        geometry,
    };
    let mut options = Options::default();
    for id in choices.facts.owned_unit_ids() {
        choices.add_unit_options(id, &mut options);
    }
    options.families()
}
