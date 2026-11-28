use super::*;
use crate::{
    engine::{MovementAttempt, apply_move},
    query::movement::{self, StepPlan},
};

pub(crate) enum CapturePlan {
    Stock {
        attempt: MovementAttempt,
        step: StepPlan,
    },
    Authored(AuthoredCapture),
}

pub(crate) struct AuthoredCapture {
    actor: PlayerId,
    unit: UnitId,
    target: UnitId,
    plot: PlotId,
}

pub(crate) fn prepare_capture(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    target: UnitId,
) -> Result<CapturePlan, String> {
    command_player(game, actor)?;
    CapturePlan::prepare_for_player(rules, game, actor, unit, target)
        .ok_or_else(|| "tactical prerequisites unmet".into())
}

impl CapturePlan {
    pub(super) fn prepare_for_player(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        unit: UnitId,
        target: UnitId,
    ) -> Option<Self> {
        let attacker = game.units.get(unit)?;
        let victim = game.units.get(target)?;
        if attacker.owner != actor
            || attacker.hp <= 0
            || !military(rules, attacker)
            || victim.hp <= 0
            || !capturable_civilian(rules, game, target)
            || !crate::visibility::unit_visible(rules, game, actor, target)
            || !crate::systems::is_at_war(game, actor, victim.owner)
            || game.board.distance(attacker.plot, victim.plot) != Some(1)
            || !stock_capture_surface(
                rules,
                attacker,
                crate::bridges::embarked_after(rules, game, attacker, victim.plot),
                (&victim.kind, victim.embarked),
                crate::bridges::deck(rules, game, victim.plot),
            )
        {
            return None;
        }
        Some(Self::Stock {
            attempt: MovementAttempt::new(unit, attacker.plot, victim.plot),
            step: movement::prepare_step(rules, game, unit, victim.plot).ok()?,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
        match self {
            Self::Stock { attempt, step } => {
                let mut events = Vec::new();
                apply_move(rules, game, actor, &attempt, step, &mut events);
                events
            }
            Self::Authored(plan) => plan.apply(rules, game),
        }
    }
}

pub(super) fn stock_capture_surface(
    rules: &Ruleset,
    attacker: &Unit,
    arrives_embarked: bool,
    (kind, embarked): (&str, bool),
    deck: bool,
) -> bool {
    stock_capture_transition_allowed(attacker.embarked, arrives_embarked, embarked)
        && (!deck
            || crate::bridges::deck_unit(rules, &attacker.kind, arrives_embarked)
                == crate::bridges::deck_unit(rules, kind, embarked))
}

pub(super) fn stock_capture_transition_allowed(
    was_embarked: bool,
    arrives_embarked: bool,
    target_embarked: bool,
) -> bool {
    !arrives_embarked || !was_embarked && target_embarked
}

/// A valid escort enters as a formation. Its anchor can handle a hostile
/// civilian on the members' shared landing surface.
pub(crate) fn stock_escort_can_enter_civilian_tile(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    (was_embarked, arrives_embarked): (bool, bool),
    target: (&str, bool),
) -> bool {
    capturable_civilian_kind(rules, target.0)
        && active_escort(rules, game, id).is_some_and(|group| {
            group.anchor != id
                && game.units.get(group.anchor).is_some_and(|anchor| {
                    anchor.hp > 0
                        && military(rules, anchor)
                        && stock_capture_transition_allowed(
                            was_embarked,
                            arrives_embarked
                                && rules.units[anchor.kind.as_str()].domain == Domain::Land,
                            target.1,
                        )
                })
        })
}

pub(crate) fn stock_replacement_slot_open(
    rules: &Ruleset,
    game: &Game,
    victim: &Unit,
    recipient: PlayerId,
) -> bool {
    use crate::query::{OccupancyLayer, great_person_occupants, occupancy_blocks};

    let surface = crate::bridges::deck(rules, game, victim.plot)
        .then(|| crate::bridges::deck_unit(rules, &victim.kind, victim.embarked));
    let civilian = OccupancyLayer::Civilian;
    !game.units.iter().any(|(_, unit)| {
        if unit.plot != victim.plot
            || unit.hp <= 0
            || surface.is_some_and(|land| {
                land != crate::bridges::deck_unit(rules, &unit.kind, unit.embarked)
            })
        {
            return false;
        }
        let other = OccupancyLayer::for_unit(rules, &unit.kind, unit.embarked);
        !matches!(other, Some(OccupancyLayer::Religious | OccupancyLayer::Air))
            && occupancy_blocks(civilian, other, unit.owner == recipient, unit.kind == "spy")
    }) && !great_person_occupants(game, |plot| plot == victim.plot)
        .any(|person| person.blocks(civilian, recipient, surface))
}

impl AuthoredCapture {
    fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let mut events = Vec::new();
        resolve_hostile_civilian_loss(
            rules,
            game,
            self.target,
            Some((self.actor, self.unit)),
            &mut events,
        );
        let captor = game.units.get_mut(self.unit).unwrap();
        if captor.plot == self.plot {
            captor.preserve_legacy_recovery_eligibility();
        } else {
            update_recovery_after_action(game, self.unit);
        }
        move_escort(
            rules,
            game,
            self.unit,
            self.plot,
            crate::MovementPoints::ZERO,
        );
        events.extend(on_unit_enter(rules, game, self.unit));
        cleanup(game);
        events.push("tactical action completed".into());
        events
    }
}
