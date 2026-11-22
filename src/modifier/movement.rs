//! Continuous unit Movement adjustments from active policies and completed wonders.
use super::{Operation, RecipientCondition, RecipientKind, Rule, Value};
use crate::{
    ids::UnitId,
    model::Game,
    ordinary_content::{
        PolicyEffect, WonderEffect, active_policy_effects, owned_wonder_definitions,
    },
    rules::{Domain, Ruleset, UnitDef},
};

impl Rule {
    pub(crate) fn is_unit_movement_rule(&self, rules: &Ruleset) -> bool {
        self.recipient == RecipientKind::Unit
            && self.conditions.contains(&RecipientCondition::SameOwner)
            && self.conditions.iter().all(|condition| match condition {
                RecipientCondition::SameOwner
                | RecipientCondition::UnitDomain(_)
                | RecipientCondition::UnitClass(_) => true,
                RecipientCondition::UnitKind(kind) => rules.units.contains_key(kind),
                _ => false,
            })
            && !self.operations.is_empty()
            && self
                .operations
                .iter()
                .all(|operation| movement_amount(*operation).is_some())
    }
}

#[derive(Clone, Copy)]
struct UnitMovementRecipient<'a> {
    kind: &'a str,
    definition: &'a UnitDef,
}

impl UnitMovementRecipient<'_> {
    fn matches_kind(self, kind: &str) -> bool {
        self.kind == kind
    }

    fn matches(self, condition: &RecipientCondition) -> bool {
        match condition {
            // Both source iterators are already scoped to the recipient's owner.
            RecipientCondition::SameOwner => true,
            RecipientCondition::UnitDomain(domain) => self.definition.domain == *domain,
            RecipientCondition::UnitClass(class) => self.definition.class == *class,
            RecipientCondition::UnitKind(kind) => self.matches_kind(kind),
            _ => false,
        }
    }

    fn rule_operations(self, rule: &Rule) -> &[Operation] {
        if rule.recipient == RecipientKind::Unit
            && rule
                .conditions
                .iter()
                .all(|condition| self.matches(condition))
        {
            &rule.operations
        } else {
            &[]
        }
    }

    fn policy_operations(self, effect: &PolicyEffect) -> impl Iterator<Item = Operation> + '_ {
        let (legacy, operations) = match effect {
            PolicyEffect::UnitMovementModifier(rule) => (None, self.rule_operations(rule)),
            PolicyEffect::MovementClass(class, amount)
                if self.matches(&RecipientCondition::UnitClass(*class)) =>
            {
                (Some(*amount), &[][..])
            }
            PolicyEffect::MovementUnit(kind, amount) if self.matches_kind(kind) => {
                (Some(*amount), &[][..])
            }
            _ => (None, &[][..]),
        };
        legacy
            .into_iter()
            .map(|amount| Operation::Add(Value::Movement(amount)))
            .chain(operations.iter().copied())
    }
}

fn movement_amount(operation: Operation) -> Option<i32> {
    match operation {
        Operation::Add(Value::Movement(amount)) => Some(amount),
        _ => None,
    }
}

pub(crate) fn unit_movement_modifier(rules: &Ruleset, game: &Game, unit: UnitId) -> i32 {
    let Some(unit) = game.units.get(unit) else {
        return 0;
    };
    let Some(definition) = rules.units.get(&unit.kind) else {
        return 0;
    };
    let recipient = UnitMovementRecipient {
        kind: &unit.kind,
        definition,
    };
    let policies = active_policy_effects(rules, game, unit.owner)
        .flat_map(|effect| recipient.policy_operations(effect))
        .filter_map(movement_amount)
        .sum::<i32>();
    if !recipient.matches(&RecipientCondition::UnitDomain(Domain::Sea)) {
        return policies;
    }
    let wonders = owned_wonder_definitions(rules, game, unit.owner)
        .flat_map(|(_, _, wonder)| {
            let legacy = wonder.effects.iter().filter_map(|effect| match effect {
                WonderEffect::NavalMovement(amount) => {
                    Some(Operation::Add(Value::Movement(*amount)))
                }
                _ => None,
            });
            legacy.chain(
                wonder
                    .modifier_rules
                    .iter()
                    .flat_map(|rule| recipient.rule_operations(rule))
                    .copied(),
            )
        })
        .filter_map(movement_amount)
        .sum::<i32>();
    policies + wonders
}
