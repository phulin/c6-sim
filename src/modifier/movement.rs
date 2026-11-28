//! Continuous and activation Movement adjustments from policies and wonders.
use super::{Operation, RecipientCondition, RecipientKind, Rule, Value};
use crate::{
    ids::{PlayerId, PlotId, UnitId},
    model::Game,
    ordinary_content::{
        PolicyEffect, WonderEffect, active_policy_effects, owned_wonder_definitions,
    },
    rules::{Domain, Ruleset, UnitDef},
    territory::{self, Territory},
};

#[derive(Clone, Copy)]
enum MovementChannel {
    Continuous,
    Activation,
}

impl MovementChannel {
    fn amount(self, operation: Operation) -> Option<i32> {
        match (self, operation) {
            (Self::Continuous, Operation::Add(Value::Movement(amount)))
            | (Self::Activation, Operation::Add(Value::ActivationMovement(amount))) => Some(amount),
            _ => None,
        }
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
                RecipientCondition::UnitKind(kind) => rules.units.contains_key(kind),
                _ => false,
            })
            && self.has_only_movement_operations(MovementChannel::Continuous)
    }

    pub(crate) fn is_unit_movement_policy_rule(&self, rules: &Ruleset) -> bool {
        self.is_unit_movement_rule(rules)
            || (self.activation_territory().is_some()
                && self.has_only_movement_operations(MovementChannel::Activation))
    }

    fn has_only_movement_operations(&self, channel: MovementChannel) -> bool {
        !self.operations.is_empty()
            && self
                .operations
                .iter()
                .all(|operation| channel.amount(*operation).is_some())
    }

    fn activation_territory(&self) -> Option<&RecipientCondition> {
        use RecipientCondition::{SameOwner, UnitInEnemyTerritory, UnitInFriendlyTerritory};
        let territory = match self.conditions.as_slice() {
            [SameOwner, territory] | [territory, SameOwner] => territory,
            _ => return None,
        };
        (self.recipient == RecipientKind::Unit
            && matches!(territory, UnitInFriendlyTerritory | UnitInEnemyTerritory))
        .then_some(territory)
    }
}

struct UnitMovementRecipient<'a> {
    kind: &'a str,
    definition: &'a UnitDef,
}

impl UnitMovementRecipient<'_> {
    fn matches(&self, condition: &RecipientCondition) -> bool {
        match condition {
            // Both source iterators are already scoped to the recipient's owner.
            RecipientCondition::SameOwner => true,
            RecipientCondition::UnitDomain(domain) => self.definition.domain == *domain,
            RecipientCondition::UnitClass(class) => self.definition.class == *class,
            RecipientCondition::UnitKind(kind) => self.kind == kind,
            _ => false,
        }
    }

    fn rule_operations<'a>(&self, rule: &'a Rule) -> &'a [Operation] {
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

    fn policy_operations<'a>(
        &self,
        effect: &'a PolicyEffect,
    ) -> impl Iterator<Item = Operation> + 'a {
        let (legacy, operations) = match effect {
            PolicyEffect::UnitMovementModifier(rule) => (None, self.rule_operations(rule)),
            PolicyEffect::MovementClass(class, amount) if self.definition.class == *class => {
                (Some(Value::Movement(*amount)), &[][..])
            }
            PolicyEffect::MovementUnit(kind, amount) if self.kind == kind => {
                (Some(Value::Movement(*amount)), &[][..])
            }
            _ => (None, &[][..]),
        };
        legacy
            .into_iter()
            .map(Operation::Add)
            .chain(operations.iter().copied())
    }
}

pub(crate) fn unit_movement_modifier(rules: &Ruleset, game: &Game, unit: UnitId) -> i32 {
    let Some(unit) = game.units.get(unit) else {
        return 0;
    };
    let Some(definition) = rules.units.get(unit.kind.as_str()) else {
        return 0;
    };
    unit_movement_modifier_for(rules, game, unit.owner, unit.kind.as_str(), definition)
}

pub(crate) fn unit_movement_modifier_for(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    kind: &str,
    definition: &UnitDef,
) -> i32 {
    let recipient = UnitMovementRecipient { kind, definition };
    let channel = MovementChannel::Continuous;
    let policies = active_policy_effects(rules, game, owner)
        .flat_map(|effect| recipient.policy_operations(effect))
        .filter_map(|operation| channel.amount(operation))
        .sum::<i32>();
    if definition.domain != Domain::Sea {
        return policies;
    }
    let wonders = owned_wonder_definitions(rules, game, owner)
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
        .filter_map(|operation| channel.amount(operation))
        .sum::<i32>();
    policies + wonders
}

pub(crate) fn unit_activation_movement_modifier(rules: &Ruleset, game: &Game, unit: UnitId) -> i32 {
    game.units.get(unit).map_or(0, |unit| {
        territory_activation_movement_modifier(rules, game, unit.owner, unit.plot)
    })
}

pub(crate) fn territory_activation_movement_modifier(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
) -> i32 {
    let owner = game.board.get(plot).and_then(|plot| plot.owner);
    let territory = territory::from_game(game, actor, owner);
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    if territory == Territory::Neutral || !stock && territory == Territory::Rival {
        return 0;
    }
    active_policy_effects(rules, game, actor)
        .map(|effect| match effect {
            PolicyEffect::UnitMovementModifier(rule) => {
                let applies = match rule.activation_territory() {
                    Some(RecipientCondition::UnitInFriendlyTerritory) => territory.is_friendly(),
                    Some(RecipientCondition::UnitInEnemyTerritory) => {
                        // Stock movement counts all foreign, non-friendly ownership here.
                        territory == Territory::Hostile || stock && territory == Territory::Rival
                    }
                    _ => false,
                };
                if applies {
                    rule.operations
                        .iter()
                        .filter_map(|&operation| MovementChannel::Activation.amount(operation))
                        .sum()
                } else {
                    0
                }
            }
            // The legacy policy effect tested plot ownership only.
            PolicyEffect::MovementFriendly(amount) if territory == Territory::Home => *amount,
            PolicyEffect::MovementEnemy(amount) if territory == Territory::Hostile => *amount,
            _ => 0,
        })
        .sum()
}
