//! Policy-owned combat strength evaluated from an immutable encounter.
use super::recipient::{Modifier, UnitCombatCondition, UnitModifier};
use crate::{
    ids::{PlayerId, PlotId, UnitId},
    model::{Era, Game, Player, PlayerKind, Unit},
    ordinary_content::active_policy_definitions,
    rules::{Ruleset, UnitClass, UnitDef},
    tactics::{AttackMethod, CombatContext},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CombatRecipientCondition {
    UnitClasses(Vec<UnitClass>),
    ExcludesUnit(crate::model::UnitKind),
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

impl CombatRecipientCondition {
    pub(crate) fn is_valid(&self) -> bool {
        !matches!(self, Self::UnitClasses(classes) if classes.is_empty())
    }
}

#[derive(Clone, Copy)]
struct CombatFacts<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    unit: &'a Unit,
    definition: &'a UnitDef,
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
            definition: rules.units.get(unit.kind)?,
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
            UnitClasses(classes) => classes.contains(&self.definition.class),
            ExcludesUnit(key) => self.unit.kind != *key,
            Attacking => self.context.attacking,
            MeleeOrReconRanged => {
                self.context.method == AttackMethod::Melee
                    || (self.context.method == AttackMethod::Ranged
                        && self.definition.class == UnitClass::Recon)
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
                .and_then(|unit| self.rules.units.get(unit.kind))
                .is_some_and(|def| def.era >= *era),
            OpponentCity => self.context.city().is_some(),
            OpponentUnit => self.context.unit().is_some(),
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

/// Resolve contributions in active policy key order, then modifier declaration order.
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
                def.modifiers
                    .iter()
                    .enumerate()
                    .filter_map(move |(effect_index, modifier)| {
                        let Modifier::Unit(UnitModifier::CombatStrength(adjustment)) = modifier
                        else {
                            return None;
                        };
                        adjustment
                            .conditions
                            .iter()
                            .all(|condition| match condition {
                                UnitCombatCondition::Encounter(condition) => {
                                    facts.matches(condition)
                                }
                                UnitCombatCondition::Unit(condition) => {
                                    condition.matches_unit(game, facts.unit, facts.definition)
                                }
                            })
                            .then_some(CombatPolicyModifier {
                                policy,
                                owner,
                                effect_index,
                                strength: adjustment.value,
                            })
                    })
            })
        })
}
