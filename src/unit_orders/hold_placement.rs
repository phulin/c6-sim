use crate::model::UnitKind;
use crate::{
    culture,
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Unit},
    query::{
        self,
        movement::observed::{Facts, Occupant},
    },
    rules::{Domain, FormationClass, Ruleset, UnitDef},
    tactics,
};

const PLOT_UNIT_LIMIT: usize = 1;

// Native plot membership is independent of the movement occupancy layers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PlotLayer {
    Default,
    Trader,
    Spy,
    Religious,
}

impl PlotLayer {
    fn for_kind(kind: UnitKind) -> Self {
        if crate::trade::is_trader(kind) {
            Self::Trader
        } else if kind == UnitKind::Spy {
            Self::Spy
        } else if crate::religion::religious_kind(kind) {
            Self::Religious
        } else {
            Self::Default
        }
    }
}

pub(crate) fn overstacked(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    overstacked_with(
        rules,
        game,
        id,
        |_| game.units.iter().map(|(_, unit)| unit),
        |_, _| true,
    )
}

pub(crate) fn overstacked_with<'g, I: Iterator<Item = &'g Unit>>(
    rules: &Ruleset,
    game: &'g Game,
    id: UnitId,
    units_at: impl Fn(PlotId) -> I,
    includes_person: impl Fn(PlayerId, PlotId) -> bool,
) -> bool {
    tactics::movement_participants(game, id)
        .filter_map(|member| game.units.get(member).filter(|unit| unit.hp > 0))
        .any(|unit| {
            let Some(member) = PlotMember::unit(rules, unit) else {
                return false;
            };
            // Skip Turn's roster includes the subject itself.
            let candidates = units_at(unit.plot)
                .filter(|candidate| candidate.plot == unit.plot && candidate.hp > 0);
            member_has_placement_count(
                rules,
                game,
                member,
                unit.plot,
                candidates,
                &includes_person,
                PLOT_UNIT_LIMIT + 1,
            )
        })
}

pub(crate) fn person_overstacked<'g>(
    rules: &Ruleset,
    game: &'g Game,
    person: &culture::Person,
    units: impl Iterator<Item = (UnitId, &'g Unit)>,
    includes_person: impl Fn(PlayerId, PlotId) -> bool,
) -> bool {
    let Some((plot, _)) = person.on_map() else {
        return false;
    };
    let units = units.filter_map(|(id, unit)| {
        (unit.plot == plot
            && unit.hp > 0
            && !game
                .systems
                .air
                .aircraft
                .get(&id)
                .is_some_and(|aircraft| matches!(aircraft.base, crate::air::Base::Carrier(_))))
        .then_some(unit)
    });
    member_has_placement_count(
        rules,
        game,
        PlotMember::person(person),
        plot,
        units,
        includes_person,
        PLOT_UNIT_LIMIT + 1,
    )
}

pub(super) fn route_plot_full(
    rules: &Ruleset,
    facts: Facts<'_>,
    members: &[(UnitId, Unit)],
    plot: PlotId,
    occupants: &[Occupant<'_>],
) -> bool {
    members
        .iter()
        .filter(|(_, unit)| unit.hp > 0)
        .any(|(_, unit)| {
            let Some(member) = PlotMember::unit(rules, unit) else {
                return false;
            };
            let candidates = occupants.iter().filter_map(|occupant| {
                if facts
                    .game
                    .systems
                    .air
                    .aircraft
                    .get(&occupant.id)
                    .is_some_and(|aircraft| matches!(aircraft.base, crate::air::Base::Carrier(_)))
                {
                    return None;
                }
                let other = rules.units.get(*occupant.kind)?;
                if other.can_trade {
                    return None;
                }
                facts.game.units.get(occupant.id)
            });
            member_has_placement_count(
                rules,
                facts.game,
                member,
                plot,
                candidates,
                |owner, plot| owner == facts.actor() || facts.visible(plot),
                PLOT_UNIT_LIMIT,
            )
        })
}

struct PlotMember<'g> {
    owner: PlayerId,
    layer: PlotLayer,
    formation: Option<(Domain, FormationClass)>,
    unit: Option<&'g Unit>,
}

impl<'g> PlotMember<'g> {
    fn unit(rules: &Ruleset, unit: &'g Unit) -> Option<Self> {
        let definition = rules.units.get(unit.kind)?;
        Some(Self {
            owner: unit.owner,
            layer: PlotLayer::for_kind(unit.kind),
            formation: formation_type(definition),
            unit: Some(unit),
        })
    }

    fn person(person: &culture::Person) -> Self {
        let domain = if culture::person_is_admiral(person) {
            Domain::Sea
        } else {
            Domain::Land
        };
        Self {
            owner: person.owner,
            layer: PlotLayer::Default,
            formation: Some((domain, FormationClass::Civilian)),
            unit: None,
        }
    }

    fn shares_placement(&self, game: &Game, other: Self) -> bool {
        self.layer == other.layer
            && !query::at_war(game, self.owner, other.owner)
            && if self.owner == other.owner {
                self.formation.is_some() && self.formation == other.formation
            } else {
                !self
                    .unit
                    .zip(other.unit)
                    .is_some_and(|(unit, other)| theological_rivals(game, unit, other))
            }
    }
}

fn member_has_placement_count<'g>(
    rules: &Ruleset,
    game: &Game,
    member: PlotMember<'_>,
    plot: PlotId,
    units: impl Iterator<Item = &'g Unit>,
    includes_person: impl Fn(PlayerId, PlotId) -> bool,
    count: usize,
) -> bool {
    if matches!(member.layer, PlotLayer::Trader | PlotLayer::Spy) {
        return false;
    }

    let units = units
        .filter_map(|candidate| PlotMember::unit(rules, candidate))
        .filter_map(|other| member.shares_placement(game, other).then_some(()));

    let people = game.systems.culture.people.iter().filter_map(|person| {
        // Linked Prophets are already in the unit store.
        let (at, _) = person.on_map()?;
        (at == plot
            && person.charges > 0
            && includes_person(person.owner, plot)
            && member.shares_placement(game, PlotMember::person(person)))
        .then_some(())
    });

    units.chain(people).nth(count - 1).is_some()
}

pub(crate) fn shares_formation_type(
    definition: &UnitDef,
    domain: Domain,
    class: FormationClass,
) -> bool {
    formation_type(definition) == Some((domain, class))
}

fn formation_type(definition: &UnitDef) -> Option<(Domain, FormationClass)> {
    (definition.domain != Domain::Air && !definition.can_trade)
        .then(|| (definition.domain, definition.formation_class()))
}

fn theological_rivals(game: &Game, a: &Unit, b: &Unit) -> bool {
    if a.religious_strength <= 0 || b.religious_strength <= 0 || a.religion == b.religion {
        return false;
    }
    let team = game.players.get(a.owner).and_then(|player| player.team);
    team.is_none() || team != game.players.get(b.owner).and_then(|player| player.team)
}
