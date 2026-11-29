use super::{Plan, hold_placement, prepare_attention, prepare_hold};
use crate::{
    engine::{Command, own_unit},
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Player, Unit},
    rules::Ruleset,
    visibility::unit_visible,
};
use std::cell::OnceCell;

#[cfg(test)]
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
    [
        Some(Command::SkipUnit { unit }),
        Some(Command::FortifyUnit { unit }),
        Some(Command::FortifyUntilHealed { unit }),
        Some(Command::RestAndRepair { unit }),
        Some(Command::SleepUnit { unit }),
        Some(Command::AlertUnit { unit }),
        (!owned.needs_orders()).then_some(Command::WakeUnit { unit }),
        (owned.hp == 100).then_some(Command::DisbandUnit { unit }),
        Some(Command::AutomateExploration { unit }),
    ]
    .into_iter()
    .flatten()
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
        let unplaced_disband = (admitted && owned.is_none() && self.allows_unplaced_disband(id))
            .then_some(Command::DisbandUnit { unit: id });
        owned
            .into_iter()
            .flat_map(move |unit| {
                choices(id, unit).filter(move |command| self.allows_owned(id, unit, command))
            })
            .chain(unplaced_disband)
    }

    pub(crate) fn npc_attention_options(
        self,
        id: UnitId,
        admitted: bool,
        include: impl Fn(&Command) -> bool + 'g,
    ) -> impl Iterator<Item = Command> + 'g {
        let owned = admitted.then(|| self.eligible_unit(id)).flatten();
        let options = [
            Command::FortifyUnit { unit: id },
            Command::FortifyUntilHealed { unit: id },
            Command::RestAndRepair { unit: id },
            Command::AlertUnit { unit: id },
        ];
        self.npc_options(id, owned, options.into_iter(), include, move |plot| {
            self.observed_units_at(plot, true).map(|(_, unit)| unit)
        })
    }

    pub(crate) fn npc_options_with_units<I: Iterator<Item = &'g Unit> + 'g>(
        self,
        id: UnitId,
        admitted: bool,
        include: impl Fn(&Command) -> bool + 'g,
        units_at: impl Fn(PlotId) -> I + 'g,
    ) -> impl Iterator<Item = Command> + 'g {
        let owned = admitted.then(|| self.eligible_unit(id)).flatten();
        let options = owned.into_iter().flat_map(move |unit| choices(id, unit));
        self.npc_options(id, owned, options, include, units_at)
    }

    fn npc_options<I: Iterator<Item = &'g Unit> + 'g>(
        self,
        id: UnitId,
        owned: Option<&'g Unit>,
        options: impl Iterator<Item = Command> + 'g,
        include: impl Fn(&Command) -> bool + 'g,
        units_at: impl Fn(PlotId) -> I + 'g,
    ) -> impl Iterator<Item = Command> + 'g {
        let overstacked = OnceCell::new();
        options.filter(move |command| {
            owned.is_some_and(|unit| {
                include(command)
                    && self.allows_owned_with_overstack(id, unit, command, || {
                        *overstacked.get_or_init(|| self.overstacked_with_units(id, &units_at))
                    })
            })
        })
    }

    pub(crate) fn allows(&self, id: UnitId, command: &Command) -> bool {
        match self.eligible_unit(id) {
            Some(unit) => self.allows_owned(id, unit, command),
            None => {
                matches!(command, Command::DisbandUnit { .. }) && self.allows_unplaced_disband(id)
            }
        }
    }

    fn allows_unplaced_disband(&self, id: UnitId) -> bool {
        self.player.alive
            && Plan::prepare_unplaced_disband(self.rules, self.game, self.actor, id).is_ok()
    }

    fn allows_owned(&self, id: UnitId, unit: &Unit, command: &Command) -> bool {
        self.allows_owned_with_overstack(id, unit, command, || {
            self.overstacked_with_units(id, |plot| {
                self.observed_units_at(plot, true).map(|(_, unit)| unit)
            })
        })
    }

    fn eligible_unit(&self, id: UnitId) -> Option<&'g Unit> {
        self.player
            .alive
            .then(|| own_unit(self.game, self.actor, id).ok())
            .flatten()
    }

    pub(crate) fn observed_units_at(
        self,
        plot: PlotId,
        published: bool,
    ) -> impl Iterator<Item = (UnitId, &'g Unit)> {
        let own = self.player.units.iter().copied().filter_map(move |id| {
            let unit = self.game.units.get(id)?;
            (unit.owner == self.actor && unit.plot == plot).then_some((id, unit))
        });
        let foreign = self
            .player
            .visible
            .contains(&plot)
            .then_some(())
            .into_iter()
            .flat_map(move |_| self.visible_foreign_units_at(plot, published));
        own.chain(foreign)
    }

    fn visible_foreign_units_at(
        self,
        plot: PlotId,
        published: bool,
    ) -> impl Iterator<Item = (UnitId, &'g Unit)> {
        let known = self
            .game
            .systems
            .entity_knowledge
            .for_player(self.actor)
            .filter(|_| published);
        let published = known
            .into_iter()
            .flat_map(move |known| known.current_units_at(plot))
            .filter_map(move |(id, _)| {
                let unit = self.game.units.get(id)?;
                (unit.owner != self.actor && unit.plot == plot).then_some((id, unit))
            });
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
                .then_some((id, unit))
            });
        published.chain(unpublished)
    }

    fn overstacked_with_units<I: Iterator<Item = &'g Unit>>(
        &self,
        id: UnitId,
        units_at: impl Fn(PlotId) -> I,
    ) -> bool {
        hold_placement::overstacked_with(self.rules, self.game, id, units_at, |owner, plot| {
            owner == self.actor || self.player.visible.contains(&plot)
        })
    }

    fn allows_owned_with_overstack(
        &self,
        id: UnitId,
        unit: &Unit,
        command: &Command,
        overstacked: impl FnOnce() -> bool,
    ) -> bool {
        if matches!(command, Command::SkipUnit { .. }) {
            return prepare_hold(self.game, id, unit, overstacked).is_ok();
        }
        if matches!(
            command,
            Command::SleepUnit { .. }
                | Command::AlertUnit { .. }
                | Command::FortifyUnit { .. }
                | Command::FortifyUntilHealed { .. }
                | Command::RestAndRepair { .. }
        ) {
            return prepare_attention(self.rules, self.game, id, unit, command, overstacked)
                .is_ok();
        }
        Plan::prepare(self.rules, self.game, id, unit, command).is_ok()
    }
}
