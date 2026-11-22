//! Continuous and activation Movement adjustments from policies and wonders.
use super::{Operation, RecipientCondition, RecipientKind, Rule, Value};
use crate::{
    ids::UnitId,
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
    definition: Option<&'a UnitDef>,
    territory: Territory,
}

impl UnitMovementRecipient<'_> {
    fn matches(&self, condition: &RecipientCondition) -> bool {
        match condition {
            // Both source iterators are already scoped to the recipient's owner.
            RecipientCondition::SameOwner => true,
            RecipientCondition::UnitDomain(domain) => {
                self.definition.is_some_and(|unit| unit.domain == *domain)
            }
            RecipientCondition::UnitClass(class) => {
                self.definition.is_some_and(|unit| unit.class == *class)
            }
            RecipientCondition::UnitKind(kind) => self.kind == kind,
            RecipientCondition::UnitInFriendlyTerritory => self.territory.is_friendly(),
            RecipientCondition::UnitInEnemyTerritory => self.territory == Territory::Hostile,
            _ => false,
        }
    }

    fn rule_operations<'a>(&self, rule: &'a Rule, channel: MovementChannel) -> &'a [Operation] {
        let applies = match channel {
            MovementChannel::Continuous => {
                rule.recipient == RecipientKind::Unit
                    && rule
                        .conditions
                        .iter()
                        .all(|condition| self.matches(condition))
            }
            MovementChannel::Activation => rule
                .activation_territory()
                .is_some_and(|condition| self.matches(condition)),
        };
        if applies { &rule.operations } else { &[] }
    }

    fn policy_operations<'a>(
        &self,
        effect: &'a PolicyEffect,
        channel: MovementChannel,
    ) -> impl Iterator<Item = Operation> + 'a {
        use RecipientCondition::{UnitClass, UnitInEnemyTerritory};

        let (legacy, operations) = match effect {
            PolicyEffect::UnitMovementModifier(rule) => (None, self.rule_operations(rule, channel)),
            PolicyEffect::MovementClass(class, amount) if self.matches(&UnitClass(*class)) => {
                (Some(Value::Movement(*amount)), &[][..])
            }
            PolicyEffect::MovementUnit(kind, amount) if self.kind == kind => {
                (Some(Value::Movement(*amount)), &[][..])
            }
            // The legacy policy effect tested plot ownership only.
            PolicyEffect::MovementFriendly(amount) if self.territory == Territory::Home => {
                (Some(Value::ActivationMovement(*amount)), &[][..])
            }
            PolicyEffect::MovementEnemy(amount) if self.matches(&UnitInEnemyTerritory) => {
                (Some(Value::ActivationMovement(*amount)), &[][..])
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
    unit_movement_in_channel(rules, game, unit, MovementChannel::Continuous)
}

pub(crate) fn unit_activation_movement_modifier(rules: &Ruleset, game: &Game, unit: UnitId) -> i32 {
    unit_movement_in_channel(rules, game, unit, MovementChannel::Activation)
}

fn unit_movement_in_channel(
    rules: &Ruleset,
    game: &Game,
    unit: UnitId,
    channel: MovementChannel,
) -> i32 {
    let Some(unit) = game.units.get(unit) else {
        return 0;
    };
    let definition = rules.units.get(unit.kind.as_str());
    let territory = match channel {
        MovementChannel::Continuous if definition.is_none() => return 0,
        MovementChannel::Continuous => Territory::Neutral,
        MovementChannel::Activation => {
            let owner = game.board.get(unit.plot).and_then(|plot| plot.owner);
            match territory::from_game(game, unit.owner, owner) {
                Territory::Neutral | Territory::Rival => return 0,
                territory => territory,
            }
        }
    };
    let recipient = UnitMovementRecipient {
        kind: &unit.kind,
        definition,
        territory,
    };
    let policies = active_policy_effects(rules, game, unit.owner)
        .flat_map(|effect| recipient.policy_operations(effect, channel))
        .filter_map(|operation| channel.amount(operation))
        .sum::<i32>();
    if matches!(channel, MovementChannel::Activation)
        || !recipient.matches(&RecipientCondition::UnitDomain(Domain::Sea))
    {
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
                    .flat_map(|rule| recipient.rule_operations(rule, channel))
                    .copied(),
            )
        })
        .filter_map(|operation| channel.amount(operation))
        .sum::<i32>();
    policies + wonders
}
