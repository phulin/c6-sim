//! Installed, contextual unit support. Queries do not mutate units or draw RNG.
use crate::{
    ids::{PlayerId, PlotId, UnitId},
    model::Game,
    modifier::{Operation, RecipientCondition, RecipientKind, RecipientLocation, Rule, Value},
    rules::Ruleset,
};
use std::collections::BTreeMap;

pub(crate) const STOCK_SIEGE_SUPPORT_RADIUS: u32 = 1;
pub(crate) const STOCK_SIEGE_SUPPORT_RANGE: i32 = 1;
pub(crate) const STOCK_DRONE_SIEGE_STRENGTH: i32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strength {
    Combat,
    Religious,
}

/// Strength support from the strongest matching other unit.
pub fn strength_bonus(rules: &Ruleset, game: &Game, id: UnitId, effect: Strength) -> i32 {
    let [bonus] = strongest_bonuses(rules, game, id, |operation| match (effect, operation) {
        (Strength::Combat, Operation::Add(Value::CombatStrength(strength)))
        | (Strength::Religious, Operation::Add(Value::ReligiousStrength(strength))) => {
            Some([strength])
        }
        _ => None,
    });
    bonus
}

/// Additional HP during recovery, which can include support from the recipient itself.
pub(crate) fn healing_bonus(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    let [bonus] = strongest_bonuses(rules, game, id, |operation| match operation {
        Operation::Add(Value::Healing(amount)) => Some([amount]),
        _ => None,
    });
    bonus
}

pub(crate) fn siege_bonuses(rules: &Ruleset, game: &Game, id: UnitId) -> (u32, i32) {
    let [range, strength] = strongest_bonuses(rules, game, id, |operation| match operation {
        Operation::Add(Value::SiegeRange(range)) => Some([range, 0]),
        Operation::Add(Value::SiegeStrength(strength)) => Some([0, strength]),
        _ => None,
    });
    (range as u32, strength)
}

/// Co-located units are within radius zero. Each bonus takes the strongest source.
fn strongest_bonuses<const N: usize>(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    operation_amounts: impl Fn(Operation) -> Option<[i32; N]>,
) -> [i32; N] {
    let Some(unit) = game.units.get(id) else {
        return [0; N];
    };
    let Some(recipient) = rules.units.get(&unit.kind) else {
        return [0; N];
    };
    let Some(owner) = game.players.get(unit.owner) else {
        return [0; N];
    };
    let location = RecipientLocation {
        owner: unit.owner,
        plot: unit.plot,
    };
    let strongest = |left: [i32; N], right: [i32; N]| {
        std::array::from_fn(|index| left[index].max(right[index]))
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
                            RecipientCondition::UnitClass(class) => *class == recipient.class,
                            _ => false,
                        })
                }) {
                    operations
                        .iter()
                        .copied()
                        .filter_map(&operation_amounts)
                        .fold([0_i32; N], |totals, amounts| {
                            std::array::from_fn(|index| {
                                totals[index].saturating_add(amounts[index])
                            })
                        })
                } else {
                    [0; N]
                }
            };
            let modifier = definition
                .support_modifier
                .as_ref()
                .filter(|rule| rule.recipient == RecipientKind::Unit)
                .map_or([0; N], |rule| assess(&rule.conditions, &rule.operations));
            let legacy = definition.support_aura.map_or([0; N], |aura| {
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
            Some(strongest(modifier, legacy))
        })
        .fold([0; N], strongest)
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
        let Some(definition) = rules.units.get(&unit.kind) else {
            continue;
        };
        let installed = definition
            .support_modifier
            .as_ref()
            .and_then(Rule::unit_start_movement_bonus)
            .unwrap_or(0);
        let bonus = installed.max(definition.adjacent_start_movement_bonus);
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
