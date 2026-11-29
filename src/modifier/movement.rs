//! Continuous and activation Movement adjustments from policies and wonders.
use super::{
    Operation, RecipientCondition, RecipientKind, Rule, Value,
    recipient::{ActivationMovementCondition, Modifier, UnitCondition, UnitModifier},
};
use crate::{
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, UnitKind},
    ordinary_content::{ActivePolicySources, WonderEffect, owned_wonder_definitions},
    rules::{Domain, Ruleset, UnitDef},
    territory::{self, Territory},
};

fn movement_amount(operation: Operation) -> Option<i32> {
    match operation {
        Operation::Add(Value::Movement(amount)) => Some(amount),
        _ => None,
    }
}

impl Rule {
    pub(crate) fn is_unit_movement_rule(&self, rules: &Ruleset) -> bool {
        self.recipient == RecipientKind::Unit
            && self.conditions.contains(&RecipientCondition::SameOwner)
            && self.conditions.iter().all(|condition| match condition {
                RecipientCondition::SameOwner
                | RecipientCondition::UnitDomain(_)
                | RecipientCondition::UnitClass(_) => true,
                RecipientCondition::UnitKind(kind) => rules.units.contains_key(*kind),
                _ => false,
            })
            && !self.operations.is_empty()
            && self
                .operations
                .iter()
                .all(|&operation| movement_amount(operation).is_some())
    }
}

struct UnitMovementRecipient<'a> {
    kind: UnitKind,
    definition: &'a UnitDef,
}

impl UnitMovementRecipient<'_> {
    fn wonder_rule_operations<'a>(&self, rule: &'a Rule) -> &'a [Operation] {
        if rule.recipient == RecipientKind::Unit
            && rule.conditions.iter().all(|condition| match condition {
                // The wonder iterator is already scoped to the recipient's owner.
                RecipientCondition::SameOwner => true,
                RecipientCondition::UnitDomain(domain) => self.definition.domain == *domain,
                RecipientCondition::UnitClass(class) => self.definition.class == *class,
                RecipientCondition::UnitKind(kind) => self.kind == *kind,
                _ => false,
            })
        {
            &rule.operations
        } else {
            &[]
        }
    }
}

fn matches_policy_condition(
    game: &Game,
    owner: PlayerId,
    unit: Option<&UnitMovementRecipient<'_>>,
    condition: UnitCondition,
) -> bool {
    match condition {
        UnitCondition::Owner(condition) => condition.matches(game, owner),
        UnitCondition::Definition(condition) => {
            unit.is_some_and(|unit| condition.matches(unit.kind, unit.definition))
        }
        _ => false,
    }
}

fn policy_unit_modifiers<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
) -> impl Iterator<Item = &'a UnitModifier> {
    ActivePolicySources::definitions(rules, game, owner, None)
        .flat_map(|(_, policy)| &policy.modifiers)
        .filter_map(|modifier| match modifier {
            Modifier::Unit(modifier) => Some(modifier),
            _ => None,
        })
}

pub(crate) fn unit_movement_modifier(rules: &Ruleset, game: &Game, unit: UnitId) -> i32 {
    let Some(unit) = game.units.get(unit) else {
        return 0;
    };
    let Some(definition) = rules.units.get(unit.kind) else {
        return 0;
    };
    unit_movement_modifier_for(rules, game, unit.owner, unit.kind, definition)
}

pub(crate) fn unit_movement_modifier_for(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    kind: UnitKind,
    definition: &UnitDef,
) -> i32 {
    let recipient = UnitMovementRecipient { kind, definition };
    let policies = policy_unit_modifiers(rules, game, owner)
        .filter_map(|modifier| match modifier {
            UnitModifier::Movement(adjustment)
                if adjustment.conditions.iter().all(|&condition| {
                    matches_policy_condition(game, owner, Some(&recipient), condition)
                }) =>
            {
                Some(adjustment.value)
            }
            _ => None,
        })
        .sum::<i32>();
    if definition.domain != Domain::Sea {
        return policies;
    }
    let wonders = owned_wonder_definitions(rules, game, owner)
        .flat_map(|(_, _, wonder)| {
            let effects = wonder.effects.iter().filter_map(|effect| match effect {
                WonderEffect::NavalMovement(amount) => Some(*amount),
                _ => None,
            });
            let rules = wonder
                .modifier_rules
                .iter()
                .flat_map(|rule| recipient.wonder_rule_operations(rule))
                .filter_map(|&operation| movement_amount(operation));
            effects.chain(rules)
        })
        .sum::<i32>();
    policies + wonders
}

pub(crate) fn unit_activation_movement_modifier(rules: &Ruleset, game: &Game, unit: UnitId) -> i32 {
    game.units.get(unit).map_or(0, |unit| {
        let recipient = rules
            .units
            .get(unit.kind)
            .map(|definition| UnitMovementRecipient {
                kind: unit.kind,
                definition,
            });
        activation_movement_modifier_for(rules, game, unit.owner, unit.plot, recipient.as_ref())
    })
}

pub(crate) fn territory_activation_movement_modifier(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
) -> i32 {
    activation_movement_modifier_for(rules, game, actor, plot, None)
}

fn activation_movement_modifier_for(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
    unit: Option<&UnitMovementRecipient<'_>>,
) -> i32 {
    let owner = game.board.get(plot).and_then(|plot| plot.owner);
    let territory = territory::from_game(game, actor, owner);
    policy_unit_modifiers(rules, game, actor)
        .filter_map(|modifier| match modifier {
            UnitModifier::ActivationMovement(adjustment)
                if adjustment
                    .conditions
                    .iter()
                    .all(|&condition| match condition {
                        ActivationMovementCondition::Unit(condition) => {
                            matches_policy_condition(game, actor, unit, condition)
                        }
                        ActivationMovementCondition::FriendlyTerritory => territory.is_friendly(),
                        ActivationMovementCondition::EnemyTerritory => {
                            matches!(territory, Territory::Hostile | Territory::Rival)
                        }
                    }) =>
            {
                Some(adjustment.value)
            }
            _ => None,
        })
        .sum()
}
