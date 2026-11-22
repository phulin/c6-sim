use super::{Plan, hold_placement, prepare_hold};
use crate::{
    engine::{Command, own_unit},
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Player, Unit},
    rules::Ruleset,
    visibility::{Observation, unit_visible},
};
use std::collections::BTreeMap;

pub(crate) fn unit(command: &Command) -> Option<UnitId> {
    match command {
        Command::SkipUnit { unit }
        | Command::FortifyUnit { unit }
        | Command::FortifyUntilHealed { unit }
        | Command::RestAndRepair { unit }
        | Command::SleepUnit { unit }
        | Command::AlertUnit { unit }
        | Command::WakeUnit { unit }
        | Command::DisbandUnit { unit }
        | Command::AutomateExploration { unit } => Some(*unit),
        _ => None,
    }
}

pub(crate) fn choices(unit: UnitId, owned: &Unit) -> impl Iterator<Item = Command> + use<> {
    let can_spend = !owned.movement.is_empty();
    [
        Some(Command::SkipUnit { unit }),
        can_spend.then_some(Command::FortifyUnit { unit }),
        can_spend.then_some(Command::FortifyUntilHealed { unit }),
        can_spend.then_some(Command::RestAndRepair { unit }),
        can_spend.then_some(Command::SleepUnit { unit }),
        can_spend.then_some(Command::AlertUnit { unit }),
        (!owned.needs_orders()).then_some(Command::WakeUnit { unit }),
        (owned.hp == 100).then_some(Command::DisbandUnit { unit }),
        Some(Command::AutomateExploration { unit }),
    ]
    .into_iter()
    .flatten()
}

pub(crate) fn observed_units_by_plot(view: &Observation) -> BTreeMap<PlotId, Vec<UnitId>> {
    let mut by_plot = BTreeMap::<_, Vec<_>>::new();
    for (id, unit) in &view.units {
        by_plot.entry(unit.plot).or_default().push(*id);
    }
    by_plot
}

#[derive(Clone, Copy)]
pub(crate) struct Orders<'g> {
    rules: &'g Ruleset,
    game: &'g Game,
    actor: PlayerId,
    player: &'g Player,
}

impl<'g> Orders<'g> {
    pub(crate) fn new(
        rules: &'g Ruleset,
        game: &'g Game,
        actor: PlayerId,
        player: &'g Player,
    ) -> Self {
        Self {
            rules,
            game,
            actor,
            player,
        }
    }

    pub(crate) fn options(self, id: UnitId, admitted: bool) -> impl Iterator<Item = Command> + 'g {
        let owned = admitted.then(|| self.eligible_unit(id)).flatten();
        owned.into_iter().flat_map(move |unit| {
            choices(id, unit).filter(move |command| self.allows_owned(id, unit, command))
        })
    }

    pub(crate) fn allows(&self, id: UnitId, command: &Command) -> bool {
        self.eligible_unit(id)
            .is_some_and(|unit| self.allows_owned(id, unit, command))
    }

    fn allows_owned(&self, id: UnitId, unit: &Unit, command: &Command) -> bool {
        self.allows_owned_with_units(id, unit, command, |plot| {
            let own = self
                .player
                .units
                .iter()
                .copied()
                .filter_map(move |own| self.game.units.get(own))
                .filter(move |unit| unit.owner == self.actor && unit.plot == plot);
            let foreign = self
                .player
                .visible
                .contains(&plot)
                .then_some(())
                .into_iter()
                .flat_map(move |_| self.visible_foreign_units_at(plot));
            own.chain(foreign)
        })
    }

    fn eligible_unit(&self, id: UnitId) -> Option<&'g Unit> {
        self.player
            .alive
            .then(|| own_unit(self.game, self.actor, id).ok())
            .flatten()
    }

    fn visible_foreign_units_at(&self, plot: PlotId) -> impl Iterator<Item = &'g Unit> {
        let known = self.game.systems.entity_knowledge.for_player(self.actor);
        let published = known
            .into_iter()
            .flat_map(move |known| known.current_units_at(plot))
            .filter_map(move |(id, _)| self.game.units.get(id))
            .filter(move |unit| unit.owner != self.actor && unit.plot == plot);
        // Directly authored games can be queried before their first publication.
        let unpublished = known
            .is_none()
            .then(|| self.game.units.iter())
            .into_iter()
            .flatten()
            .filter_map(move |(id, unit)| {
                (unit.owner != self.actor
                    && unit.plot == plot
                    && unit_visible(self.rules, self.game, self.actor, id))
                .then_some(unit)
            });
        published.chain(unpublished)
    }

    pub(crate) fn allows_with_units<I: Iterator<Item = &'g Unit>>(
        &self,
        id: UnitId,
        command: &Command,
        units_at: impl Fn(PlotId) -> I,
    ) -> bool {
        let Some(unit) = self.eligible_unit(id) else {
            return false;
        };
        self.allows_owned_with_units(id, unit, command, units_at)
    }

    fn allows_owned_with_units<I: Iterator<Item = &'g Unit>>(
        &self,
        id: UnitId,
        unit: &Unit,
        command: &Command,
        units_at: impl Fn(PlotId) -> I,
    ) -> bool {
        if matches!(command, Command::SkipUnit { .. }) {
            // The player can attempt Skip Turn unless the known occupants already overstack
            // this unit or its escort. The engine checks complete occupancy on execution.
            let visible = &self.player.visible;
            return prepare_hold(self.game, id, unit, || {
                hold_placement::overstacked_with(
                    self.rules,
                    self.game,
                    id,
                    units_at,
                    |owner, plot| owner == self.actor || visible.contains(&plot),
                )
            })
            .is_ok();
        }
        Plan::prepare(self.rules, self.game, id, unit, command).is_ok()
    }
}
