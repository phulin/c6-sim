//! Installed, contextual unit support. Queries do not mutate units or draw RNG.
use crate::{
    ids::{PlayerId, PlotId, UnitId},
    model::Game,
    modifier::{Operation, RecipientCondition, RecipientKind, RecipientLocation, Value},
    rules::Ruleset,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strength {
    Combat,
    Religious,
}

/// Strength support from the strongest matching other unit.
pub fn strength_bonus(rules: &Ruleset, game: &Game, id: UnitId, effect: Strength) -> i32 {
    strongest_bonus(rules, game, id, |operation| match (effect, operation) {
        (Strength::Combat, Operation::Add(Value::CombatStrength(strength)))
        | (Strength::Religious, Operation::Add(Value::ReligiousStrength(strength))) => {
            Some(strength)
        }
        _ => None,
    })
}

/// Additional HP during recovery, which can include support from the recipient itself.
pub(crate) fn healing_bonus(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    strongest_bonus(rules, game, id, |operation| match operation {
        Operation::Add(Value::Healing(amount)) => Some(amount),
        _ => None,
    })
}

/// Distinct units sharing a hex are within radius zero. Sources never stack.
fn strongest_bonus(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    operation_amount: impl Fn(Operation) -> Option<i32>,
) -> i32 {
    let Some(unit) = game.units.get(id) else {
        return 0;
    };
    let Some(recipient) = rules.units.get(&unit.kind) else {
        return 0;
    };
    let Some(owner) = game.players.get(unit.owner) else {
        return 0;
    };
    let location = RecipientLocation {
        owner: unit.owner,
        plot: unit.plot,
    };
    owner
        .units
        .iter()
        .filter_map(|source_id| {
            let source = game.units.get(*source_id)?;
            let definition = rules.units.get(&source.kind)?;
            let assess = |conditions: &[RecipientCondition], operations: &[Operation]| {
                if conditions.iter().all(|condition| {
                    location
                        .matches_condition(
                            &game.board,
                            source.owner,
                            || Some(source.plot),
                            condition,
                        )
                        .unwrap_or_else(|| match condition {
                            RecipientCondition::OtherUnit => *source_id != id,
                            RecipientCondition::UnitDomain(domain) => *domain == recipient.domain,
                            _ => false,
                        })
                }) {
                    operations
                        .iter()
                        .copied()
                        .filter_map(&operation_amount)
                        .fold(0, i32::saturating_add)
                } else {
                    0
                }
            };
            let modifier = definition
                .support_modifier
                .as_ref()
                .filter(|rule| rule.recipient == RecipientKind::Unit)
                .map_or(0, |rule| assess(&rule.conditions, &rule.operations));
            let legacy = definition.support_aura.map_or(0, |aura| {
                assess(
                    &[
                        RecipientCondition::SameOwner,
                        RecipientCondition::OtherUnit,
                        RecipientCondition::UnitDomain(aura.recipient_domain),
                        RecipientCondition::WithinRadius(aura.range),
                    ],
                    &[
                        Operation::Add(Value::CombatStrength(aura.combat_strength)),
                        Operation::Add(Value::ReligiousStrength(aura.religious_strength)),
                    ],
                )
            });
            Some(modifier.max(legacy))
        })
        .fold(0, i32::max)
}

/// Sample the strongest movement support at each covered hex once per activation.
pub(crate) fn start_movement_bonuses(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    units: &[UnitId],
) -> BTreeMap<PlotId, u8> {
    let geometry = game.board.geometry();
    let mut bonuses = BTreeMap::<_, u8>::new();
    for &id in units {
        let Some(unit) = game.units.get(id) else {
            continue;
        };
        if unit.owner != owner || unit.hp <= 0 {
            continue;
        }
        let bonus = rules
            .units
            .get(&unit.kind)
            .map_or(0, |definition| definition.adjacent_start_movement_bonus);
        if bonus == 0 || game.board.get(unit.plot).is_none() {
            continue;
        }
        let mut neighbors = [PlotId(0); 6];
        for plot in std::iter::once(unit.plot).chain(
            geometry
                .neighbors_into(unit.plot, &mut neighbors)
                .iter()
                .copied(),
        ) {
            let current = bonuses.entry(plot).or_default();
            *current = (*current).max(bonus);
        }
    }
    bonuses
}
