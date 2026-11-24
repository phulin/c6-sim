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
    fn for_kind(kind: &str) -> Self {
        if crate::trade::is_trader(kind) {
            Self::Trader
        } else if kind == "spy" {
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

pub(super) fn overstacked_with<'g, I: Iterator<Item = &'g Unit>>(
    rules: &Ruleset,
    game: &'g Game,
    id: UnitId,
    units_at: impl Fn(PlotId) -> I,
    includes_person: impl Fn(PlayerId, PlotId) -> bool,
) -> bool {
    tactics::movement_participants(game, id)
        .filter_map(|member| game.units.get(member).filter(|unit| unit.hp > 0))
        .any(|unit| {
            // Skip Turn's roster includes the subject itself.
            let candidates = units_at(unit.plot)
                .filter(|candidate| candidate.plot == unit.plot && candidate.hp > 0);
            member_has_placement_count(
                rules,
                game,
                unit,
                unit.plot,
                candidates,
                &includes_person,
                PLOT_UNIT_LIMIT + 1,
            )
        })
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
                let other = rules.units.get_kind(occupant.kind)?;
                if other.can_trade {
                    return None;
                }
                facts.game.units.get(occupant.id)
            });
            member_has_placement_count(
                rules,
                facts.game,
                unit,
                plot,
                candidates,
                |owner, plot| owner == facts.actor() || facts.visible(plot),
                PLOT_UNIT_LIMIT,
            )
        })
}

fn member_has_placement_count<'g>(
    rules: &Ruleset,
    game: &Game,
    unit: &Unit,
    plot: PlotId,
    units: impl Iterator<Item = &'g Unit>,
    includes_person: impl Fn(PlayerId, PlotId) -> bool,
    count: usize,
) -> bool {
    let layer = PlotLayer::for_kind(&unit.kind);
    if matches!(layer, PlotLayer::Trader | PlotLayer::Spy) {
        return false;
    }
    let Some(definition) = rules.units.get_kind(&unit.kind) else {
        return false;
    };

    let units = units.filter_map(|candidate| {
        if PlotLayer::for_kind(&candidate.kind) != layer
            || query::at_war(game, unit.owner, candidate.owner)
        {
            return None;
        }
        let other = rules.units.get_kind(&candidate.kind)?;
        let counts = if unit.owner == candidate.owner {
            !other.can_trade
                && shares_formation_type(definition, other.domain, other.formation_class())
        } else {
            !theological_rivals(game, unit, candidate)
        };
        counts.then_some(())
    });

    let people = game.systems.culture.people.iter().filter_map(|person| {
        // Linked Prophets are already in the unit store.
        let (at, _) = person.on_map()?;
        if layer != PlotLayer::Default
            || at != plot
            || person.charges == 0
            || !includes_person(person.owner, plot)
            || query::at_war(game, unit.owner, person.owner)
        {
            return None;
        }
        let counts = if unit.owner == person.owner {
            let domain = if culture::person_is_admiral(person) {
                Domain::Sea
            } else {
                Domain::Land
            };
            shares_formation_type(definition, domain, FormationClass::Civilian)
        } else {
            true
        };
        counts.then_some(())
    });

    units.chain(people).nth(count - 1).is_some()
}

pub(crate) fn shares_formation_type(
    definition: &UnitDef,
    domain: Domain,
    class: FormationClass,
) -> bool {
    domain != Domain::Air
        && definition.domain == domain
        && !definition.can_trade
        && definition.formation_class() == class
}

fn theological_rivals(game: &Game, a: &Unit, b: &Unit) -> bool {
    if a.religious_strength <= 0 || b.religious_strength <= 0 || a.religion == b.religion {
        return false;
    }
    let team = game.players.get(a.owner).and_then(|player| player.team);
    team.is_none() || team != game.players.get(b.owner).and_then(|player| player.team)
}
