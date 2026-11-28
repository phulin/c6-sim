//! Policy-owned combat strength evaluated from an immutable encounter.
use super::{Operation, Value};
use crate::{
    ids::{PlayerId, PlotId, UnitId},
    model::{Era, Game, Key, Player, PlayerKind, Unit},
    ordinary_content::{CombatCondition, PolicyEffect, active_policy_definitions},
    rules::{Ruleset, UnitClass},
    tactics::{AttackMethod, CombatContext},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CombatRecipientCondition {
    UnitClasses(Vec<UnitClass>),
    ExcludesUnit(Key),
    Attacking,
    /// Ordinary melee or a Recon unit's ordinary ranged attack method.
    MeleeOrReconRanged,
    /// Ownership of the encounter's destination plot, optionally including its neighbors.
    FriendlyBattlePlot {
        include_adjacent: bool,
    },
    OpponentPlayerKind(PlayerKind),
    OpponentDifferentReligion,
    OpponentUnitEraAtLeast(Era),
    OpponentCity,
    OpponentUnit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CombatModifier {
    /// All conditions must match the same unit and encounter.
    #[serde(default)]
    pub conditions: Vec<CombatRecipientCondition>,
    pub operation: Operation,
}

impl CombatModifier {
    pub(crate) fn is_valid(&self) -> bool {
        self.strength().is_some()
            && self.conditions.iter().all(|condition| match condition {
                CombatRecipientCondition::UnitClasses(classes) => !classes.is_empty(),
                // An excluded unit may be absent from a custom catalog.
                CombatRecipientCondition::ExcludesUnit(key) => !key.is_empty(),
                _ => true,
            })
    }

    fn strength(&self) -> Option<i32> {
        match self.operation {
            Operation::Add(Value::CombatStrength(n)) => Some(n),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
struct CombatFacts<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    unit: &'a Unit,
    class: UnitClass,
    context: CombatContext,
}

impl<'a> CombatFacts<'a> {
    fn resolve(
        rules: &'a Ruleset,
        game: &'a Game,
        unit: UnitId,
        context: CombatContext,
    ) -> Option<Self> {
        let unit = game.units.get(unit)?;
        Some(Self {
            rules,
            game,
            unit,
            class: rules.units.get_kind(&unit.kind)?.class,
            context,
        })
    }

    fn opponent_unit(&self) -> Option<&Unit> {
        self.context.unit().and_then(|id| self.game.units.get(id))
    }

    fn opponent_player(&self) -> Option<&Player> {
        let owner = self.opponent_unit().map(|unit| unit.owner).or_else(|| {
            self.context
                .city()
                .and_then(|id| self.game.cities.get(id))
                .map(|city| city.owner)
        })?;
        self.game.players.get(owner)
    }

    fn friendly_plot(&self, plot: PlotId) -> bool {
        self.game
            .board
            .get(plot)
            .is_some_and(|plot| plot.owner == Some(self.unit.owner))
    }

    fn matches(&self, condition: &CombatRecipientCondition) -> bool {
        use CombatRecipientCondition::*;
        match condition {
            UnitClasses(classes) => classes.contains(&self.class),
            ExcludesUnit(key) => self.unit.kind != *key,
            Attacking => self.context.attacking,
            MeleeOrReconRanged => {
                self.context.method == AttackMethod::Melee
                    || (self.context.method == AttackMethod::Ranged
                        && self.class == UnitClass::Recon)
            }
            FriendlyBattlePlot { include_adjacent } => {
                let battle = self.context.to;
                let mut neighbors = [PlotId(0); 6];
                self.friendly_plot(battle)
                    || (*include_adjacent
                        && self
                            .game
                            .board
                            .neighbors_into(battle, &mut neighbors)
                            .iter()
                            .any(|&plot| self.friendly_plot(plot)))
            }
            OpponentPlayerKind(kind) => self
                .opponent_player()
                .is_some_and(|player| player.kind == *kind),
            OpponentDifferentReligion => self
                .game
                .players
                .get(self.unit.owner)
                .and_then(|player| player.religion)
                .zip(self.opponent_player().and_then(|player| player.religion))
                .is_some_and(|(own, opponent)| own != opponent),
            OpponentUnitEraAtLeast(era) => self
                .opponent_unit()
                .and_then(|unit| self.rules.units.get_kind(&unit.kind))
                .is_some_and(|def| def.era >= *era),
            OpponentCity => self.context.city().is_some(),
            OpponentUnit => self.context.unit().is_some(),
        }
    }

    fn matches_legacy(&self, condition: CombatCondition) -> bool {
        use CombatRecipientCondition::*;
        let condition = match condition {
            CombatCondition::All => return true,
            CombatCondition::MeleeAttack => {
                return self.matches(&Attacking)
                    && self.matches(&MeleeOrReconRanged)
                    && self.unit.kind != "warrior_monk";
            }
            CombatCondition::Barbarians => OpponentPlayerKind(PlayerKind::Barbarian),
            CombatCondition::FriendlyTerritory => FriendlyBattlePlot {
                include_adjacent: false,
            },
            CombatCondition::HomeOrAdjacent => FriendlyBattlePlot {
                include_adjacent: true,
            },
            CombatCondition::OtherReligion => OpponentDifferentReligion,
            CombatCondition::EnemyEraAtLeast(era) => OpponentUnitEraAtLeast(era),
            CombatCondition::Cities => OpponentCity,
            CombatCondition::Units => OpponentUnit,
            // This legacy predicate belongs to the theological combat evaluator.
            CombatCondition::ReligiousFriendly => return false,
        };
        self.matches(&condition)
    }

    fn policy_strength(&self, effect: &PolicyEffect) -> Option<i32> {
        match effect {
            PolicyEffect::CombatModifier(modifier)
                if modifier
                    .conditions
                    .iter()
                    .all(|condition| self.matches(condition)) =>
            {
                modifier.strength()
            }
            PolicyEffect::Combat(condition, amount) if self.matches_legacy(*condition) => {
                Some(*amount)
            }
            PolicyEffect::ClassCombat(classes, amount) if classes.contains(&self.class) => {
                Some(*amount)
            }
            _ => None,
        }
    }
}

/// An applicable ordinary combat strength adjustment from the recipient unit's active policies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CombatPolicyModifier {
    pub policy: crate::model::PolicyKind,
    pub owner: PlayerId,
    pub effect_index: usize,
    pub strength: i32,
}

/// Resolve contributions in active policy key order, then effect declaration order.
pub fn combat_policy_modifiers<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    unit: UnitId,
    context: &CombatContext,
) -> impl Iterator<Item = CombatPolicyModifier> + 'a {
    CombatFacts::resolve(rules, game, unit, *context)
        .into_iter()
        .flat_map(move |facts| {
            let owner = facts.unit.owner;
            active_policy_definitions(rules, game, owner).flat_map(move |(policy, def)| {
                def.effects
                    .iter()
                    .enumerate()
                    .filter_map(move |(effect_index, effect)| {
                        Some(CombatPolicyModifier {
                            policy,
                            owner,
                            effect_index,
                            strength: facts.policy_strength(effect)?,
                        })
                    })
            })
        })
}
