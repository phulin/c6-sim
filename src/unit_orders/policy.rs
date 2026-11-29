use super::{Plan, hold_placement, prepare_order};
use crate::{
    engine::{Command, own_unit},
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Player, Unit},
    rules::Ruleset,
    visibility::unit_visible,
};
use std::cell::OnceCell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Skip,
    Fortify,
    FortifyUntilHealed,
    RestAndRepair,
    Sleep,
    Alert,
    Wake,
    Disband,
    AutomateExploration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Order {
    pub(crate) unit: UnitId,
    pub(crate) kind: Kind,
}

impl Order {
    pub(crate) fn from_command(command: &Command) -> Option<Self> {
        let (unit, kind) = match *command {
            Command::SkipUnit { unit } => (unit, Kind::Skip),
            Command::FortifyUnit { unit } => (unit, Kind::Fortify),
            Command::FortifyUntilHealed { unit } => (unit, Kind::FortifyUntilHealed),
            Command::RestAndRepair { unit } => (unit, Kind::RestAndRepair),
            Command::SleepUnit { unit } => (unit, Kind::Sleep),
            Command::AlertUnit { unit } => (unit, Kind::Alert),
            Command::WakeUnit { unit } => (unit, Kind::Wake),
            Command::DisbandUnit { unit } => (unit, Kind::Disband),
            Command::AutomateExploration { unit } => (unit, Kind::AutomateExploration),
            _ => return None,
        };
        Some(Self { unit, kind })
    }

    pub(crate) fn command(self) -> Command {
        let Self { unit, kind } = self;
        match kind {
            Kind::Skip => Command::SkipUnit { unit },
            Kind::Fortify => Command::FortifyUnit { unit },
            Kind::FortifyUntilHealed => Command::FortifyUntilHealed { unit },
            Kind::RestAndRepair => Command::RestAndRepair { unit },
            Kind::Sleep => Command::SleepUnit { unit },
            Kind::Alert => Command::AlertUnit { unit },
            Kind::Wake => Command::WakeUnit { unit },
            Kind::Disband => Command::DisbandUnit { unit },
            Kind::AutomateExploration => Command::AutomateExploration { unit },
        }
    }
}

#[cfg(test)]
pub(crate) fn unit(command: &Command) -> Option<UnitId> {
    Order::from_command(command).map(|order| order.unit)
}

fn choices(unit: UnitId, owned: &Unit) -> impl Iterator<Item = Order> + use<> {
    [
        Some(Kind::Skip),
        Some(Kind::Fortify),
        Some(Kind::FortifyUntilHealed),
        Some(Kind::RestAndRepair),
        Some(Kind::Sleep),
        Some(Kind::Alert),
        (!owned.needs_orders()).then_some(Kind::Wake),
        (owned.hp == 100).then_some(Kind::Disband),
        Some(Kind::AutomateExploration),
    ]
    .into_iter()
    .flatten()
    .map(move |kind| Order { unit, kind })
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
            .then_some(Order {
                unit: id,
                kind: Kind::Disband,
            });
        owned
            .into_iter()
            .flat_map(move |unit| {
                choices(id, unit).filter(move |order| self.allows_owned(unit, *order))
            })
            .chain(unplaced_disband)
            .map(Order::command)
    }

    pub(crate) fn npc_attention_options(
        self,
        id: UnitId,
        admitted: bool,
        include: impl Fn(Order) -> bool + 'g,
    ) -> impl Iterator<Item = Order> + 'g {
        let owned = admitted.then(|| self.eligible_unit(id)).flatten();
        let options = [
            Kind::Fortify,
            Kind::FortifyUntilHealed,
            Kind::RestAndRepair,
            Kind::Alert,
        ]
        .into_iter()
        .map(move |kind| Order { unit: id, kind });
        self.npc_options(id, owned, options, include, move |plot| {
            self.observed_units_at(plot, true).map(|(_, unit)| unit)
        })
    }

    pub(crate) fn npc_options_with_units<I: Iterator<Item = &'g Unit> + 'g>(
        self,
        id: UnitId,
        admitted: bool,
        include: impl Fn(Order) -> bool + 'g,
        units_at: impl Fn(PlotId) -> I + 'g,
    ) -> impl Iterator<Item = Order> + 'g {
        let owned = admitted.then(|| self.eligible_unit(id)).flatten();
        let options = owned.into_iter().flat_map(move |unit| choices(id, unit));
        self.npc_options(id, owned, options, include, units_at)
    }

    fn npc_options<I: Iterator<Item = &'g Unit> + 'g>(
        self,
        id: UnitId,
        owned: Option<&'g Unit>,
        options: impl Iterator<Item = Order> + 'g,
        include: impl Fn(Order) -> bool + 'g,
        units_at: impl Fn(PlotId) -> I + 'g,
    ) -> impl Iterator<Item = Order> + 'g {
        let overstacked = OnceCell::new();
        options.filter(move |&order| {
            owned.is_some_and(|unit| {
                include(order)
                    && prepare_order(self.rules, self.game, id, unit, order.kind, || {
                        *overstacked.get_or_init(|| self.overstacked_with_units(id, &units_at))
                    })
                    .is_ok()
            })
        })
    }

    pub(crate) fn allows(&self, id: UnitId, command: &Command) -> bool {
        let Some(order) = Order::from_command(command).filter(|order| order.unit == id) else {
            return false;
        };
        match self.eligible_unit(id) {
            Some(unit) => self.allows_owned(unit, order),
            None => order.kind == Kind::Disband && self.allows_unplaced_disband(id),
        }
    }

    fn allows_unplaced_disband(&self, id: UnitId) -> bool {
        self.player.alive
            && Plan::prepare_unplaced_disband(self.rules, self.game, self.actor, id).is_ok()
    }

    fn allows_owned(&self, unit: &Unit, order: Order) -> bool {
        prepare_order(self.rules, self.game, order.unit, unit, order.kind, || {
            self.overstacked_with_units(order.unit, |plot| {
                self.observed_units_at(plot, true).map(|(_, unit)| unit)
            })
        })
        .is_ok()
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::StandingOrder;

    #[test]
    fn compact_orders_preserve_public_order_and_conditional_slots() {
        let unit = UnitId(9);
        let mut state = Unit {
            hp: 100,
            ..Default::default()
        };
        let commands = |state: &Unit| -> Vec<_> {
            choices(unit, state)
                .map(|order| {
                    let command = order.command();
                    assert_eq!(Order::from_command(&command), Some(order));
                    command
                })
                .collect()
        };
        assert_eq!(
            commands(&state),
            [
                Command::SkipUnit { unit },
                Command::FortifyUnit { unit },
                Command::FortifyUntilHealed { unit },
                Command::RestAndRepair { unit },
                Command::SleepUnit { unit },
                Command::AlertUnit { unit },
                Command::DisbandUnit { unit },
                Command::AutomateExploration { unit },
            ]
        );
        state.standing_order = StandingOrder::Sleep;
        state.hp = 80;
        assert_eq!(
            commands(&state),
            [
                Command::SkipUnit { unit },
                Command::FortifyUnit { unit },
                Command::FortifyUntilHealed { unit },
                Command::RestAndRepair { unit },
                Command::SleepUnit { unit },
                Command::AlertUnit { unit },
                Command::WakeUnit { unit },
                Command::AutomateExploration { unit },
            ]
        );
    }
}
