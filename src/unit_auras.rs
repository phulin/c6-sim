//! Installed, contextual unit support. Queries do not mutate units or draw RNG.
use crate::{
    ids::{PlayerId, PlotId, UnitId},
    model::Game,
    modifier::{Operation, RecipientCondition, RecipientKind, RecipientLocation, Rule, Value},
    rules::{Domain, Ruleset, UnitClass, UnitDef},
};
use std::collections::BTreeMap;

pub(crate) const STOCK_SIEGE_SUPPORT_RADIUS: u32 = 1;
pub(crate) const STOCK_SIEGE_SUPPORT_RANGE: i32 = 1;
pub(crate) const STOCK_DRONE_SIEGE_STRENGTH: i32 = 5;

#[derive(Clone, Copy)]
pub(crate) struct UnitAuraRecipient {
    id: Option<UnitId>,
    location: RecipientLocation,
    domain: Domain,
    class: UnitClass,
}

impl UnitAuraRecipient {
    pub(crate) fn from_unit<'a>(
        rules: &'a Ruleset,
        game: &Game,
        id: UnitId,
    ) -> Option<(Self, &'a UnitDef)> {
        let unit = game.units.get(id)?;
        let definition = rules.units.get_kind(&unit.kind)?;
        Some((
            Self {
                id: Some(id),
                location: RecipientLocation {
                    owner: unit.owner,
                    plot: unit.plot,
                },
                domain: definition.domain,
                class: definition.class,
            },
            definition,
        ))
    }

    pub(crate) fn matches(
        self,
        game: &Game,
        source: RecipientLocation,
        source_unit: Option<UnitId>,
        conditions: &[RecipientCondition],
    ) -> bool {
        conditions.iter().all(|condition| {
            self.location
                .matches_condition(&game.board, source.owner, || Some(source.plot), condition)
                .unwrap_or_else(|| self.matches_unit_condition(source_unit, condition))
        })
    }

    pub(crate) fn matches_unit_condition(
        self,
        source_unit: Option<UnitId>,
        condition: &RecipientCondition,
    ) -> bool {
        match condition {
            RecipientCondition::OtherUnit => source_unit.is_some() && source_unit != self.id,
            RecipientCondition::UnitDomain(domain) => *domain == self.domain,
            RecipientCondition::UnitClass(class) => *class == self.class,
            _ => false,
        }
    }
}

pub(crate) fn additive_amounts<const N: usize>(
    operations: &[Operation],
    operation_amounts: impl Fn(Operation) -> Option<[i32; N]>,
) -> [i32; N] {
    operations
        .iter()
        .copied()
        .filter_map(operation_amounts)
        .fold([0_i32; N], |totals, amounts| {
            std::array::from_fn(|index| totals[index].saturating_add(amounts[index]))
        })
}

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
    let [bonus] = strongest_bonuses(rules, game, id, healing_amount);
    bonus
}

pub(crate) fn round_healing_bonus(rules: &Ruleset, game: &Game, id: UnitId) -> i64 {
    support_bonuses(rules, game, id, healing_amount)
        .map(|[amount]| i64::from(amount))
        .sum()
}

pub(crate) fn round_great_person_healing_bonus(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    plot: PlotId,
    domain: Domain,
) -> i64 {
    let recipient = UnitAuraRecipient {
        id: None,
        location: RecipientLocation { owner, plot },
        domain,
        class: UnitClass::Civilian,
    };
    support_bonuses_for_recipient(rules, game, Some(recipient), healing_amount)
        .map(|[amount]| i64::from(amount))
        .sum()
}

fn healing_amount(operation: Operation) -> Option<[i32; 1]> {
    match operation {
        Operation::Add(Value::Healing(amount)) => Some([amount]),
        _ => None,
    }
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
    let strongest = |left: [i32; N], right: [i32; N]| {
        std::array::from_fn(|index| left[index].max(right[index]))
    };
    support_bonuses(rules, game, id, operation_amounts).fold([0; N], strongest)
}

fn support_bonuses<'a, const N: usize>(
    rules: &'a Ruleset,
    game: &'a Game,
    id: UnitId,
    operation_amounts: impl Fn(Operation) -> Option<[i32; N]> + 'a,
) -> impl Iterator<Item = [i32; N]> + 'a {
    let recipient = UnitAuraRecipient::from_unit(rules, game, id).map(|(recipient, _)| recipient);
    support_bonuses_for_recipient(rules, game, recipient, operation_amounts)
}

fn support_bonuses_for_recipient<'a, const N: usize>(
    rules: &'a Ruleset,
    game: &'a Game,
    recipient: Option<UnitAuraRecipient>,
    operation_amounts: impl Fn(Operation) -> Option<[i32; N]> + 'a,
) -> impl Iterator<Item = [i32; N]> + 'a {
    recipient
        .and_then(|recipient| game.players.get(recipient.location.owner))
        .into_iter()
        .flat_map(|owner| &owner.units)
        .filter_map(move |source_id| {
            let recipient = recipient?;
            let source = game.units.get(*source_id)?;
            let definition = rules.units.get_kind(&source.kind)?;
            let location = RecipientLocation {
                owner: source.owner,
                plot: source.plot,
            };
            let assess = |conditions: &[RecipientCondition], operations: &[Operation]| {
                if recipient.matches(game, location, Some(*source_id), conditions) {
                    additive_amounts(operations, &operation_amounts)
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
            Some(std::array::from_fn(|index| {
                modifier[index].max(legacy[index])
            }))
        })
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
        let Some(definition) = rules.units.get_kind(&unit.kind) else {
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
