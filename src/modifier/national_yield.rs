//! City-State counts and the policy adjustments applied to recurring national yields.
use super::{Operation, RecipientKind, Value};
use crate::{
    diplomacy::suzerain,
    ids::PlayerId,
    model::{Game, PlayerKind},
    ordinary_content::{ActivePolicySources, PolicyEffect, active_policy_effects},
    rules::Ruleset,
    yields::Yields,
};
use serde::{Deserialize, Serialize};
use std::cell::LazyCell;

/// Counted inputs are derived from the current diplomacy state for the policy owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CityStateCount {
    /// Live City-States of which the player is the current Suzerain.
    Suzerainties,
    /// Real Envoys assigned to live City-States, including retained wartime Envoys.
    AssignedEnvoys,
}

/// Flat yields are in hundredths. Science and Culture rates are percentage points.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NationalYieldModifier {
    pub recipient: RecipientKind,
    pub count: CityStateCount,
    pub operations: Vec<Operation>,
}

impl NationalYieldModifier {
    pub(crate) fn is_valid(&self) -> bool {
        self.recipient == RecipientKind::Player
            && !self.operations.is_empty()
            && self.operations.iter().all(|operation| {
                matches!(
                    (self.count, operation),
                    (
                        CityStateCount::Suzerainties,
                        Operation::Add(
                            Value::Gold(_)
                                | Value::Science(_)
                                | Value::Culture(_)
                                | Value::Faith(_)
                        ) | Operation::AddPercent(Value::Science(_) | Value::Culture(_))
                    ) | (
                        CityStateCount::AssignedEnvoys,
                        Operation::Add(Value::Gold(_))
                    )
                )
            })
    }
}

pub(crate) fn live_suzerain_count(game: &Game, actor: PlayerId) -> i32 {
    game.players
        .iter()
        .filter(|(id, p)| {
            p.alive && p.kind == PlayerKind::CityState && suzerain(game, *id) == Some(actor)
        })
        .count()
        .min(i32::MAX as usize) as i32
}

/// Legacy effects supply the same operations for their national channels. Their
/// remaining local channels still belong to the city yield stage.
fn visit_policy_operations<'a>(
    effects: impl Iterator<Item = &'a PolicyEffect>,
    mut visit: impl FnMut(CityStateCount, Operation),
) {
    use CityStateCount::{AssignedEnvoys, Suzerainties};
    use Operation::{Add, AddPercent};
    use Value::{Culture, Faith, Gold, Science};

    for effect in effects {
        match effect {
            PolicyEffect::NationalYieldModifier(modifier) if modifier.is_valid() => {
                for &operation in &modifier.operations {
                    visit(modifier.count, operation);
                }
            }
            PolicyEffect::SuzerainYields(yields) => {
                for value in [
                    Gold(yields.gold),
                    Science(yields.science),
                    Culture(yields.culture),
                    Faith(yields.faith),
                ] {
                    visit(Suzerainties, Add(value));
                }
            }
            PolicyEffect::EnvoyGold(gold) => visit(AssignedEnvoys, Add(Gold(*gold))),
            PolicyEffect::SuzerainYieldPercent(yields) => {
                visit(Suzerainties, AddPercent(Science(yields.science)));
                visit(Suzerainties, AddPercent(Culture(yields.culture)));
            }
            _ => {}
        }
    }
}

pub(crate) fn national_policy_yields(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    policies: Option<&ActivePolicySources<'_>>,
) -> Yields {
    let Some(player) = game
        .players
        .get(actor)
        .filter(|p| p.alive && p.kind == PlayerKind::Major)
    else {
        return Yields::ZERO;
    };
    let suzerainties = LazyCell::new(|| i64::from(live_suzerain_count(game, actor)));
    let assigned_envoys = LazyCell::new(|| {
        player
            .envoys
            .iter()
            .filter(|(id, _)| {
                game.players
                    .get(**id)
                    .is_some_and(|target| target.alive && target.kind == PlayerKind::CityState)
            })
            .fold(0i64, |sum, (_, n)| sum.saturating_add(i64::from(*n)))
    });
    let (mut gold, mut science, mut culture, mut faith) = (0i64, 0i64, 0i64, 0i64);
    let effects = ActivePolicySources::effects(rules, game, actor, policies);
    visit_policy_operations(effects, |count, operation| {
        let (total, rate) = match operation {
            Operation::Add(Value::Gold(rate)) => (&mut gold, rate),
            Operation::Add(Value::Science(rate)) => (&mut science, rate),
            Operation::Add(Value::Culture(rate)) => (&mut culture, rate),
            Operation::Add(Value::Faith(rate)) => (&mut faith, rate),
            _ => return,
        };
        if rate != 0 {
            let count = match count {
                CityStateCount::Suzerainties => *suzerainties,
                CityStateCount::AssignedEnvoys => *assigned_envoys,
            };
            *total = total.saturating_add(i64::from(rate).saturating_mul(count));
        }
    });
    let [gold, science, culture, faith] =
        [gold, science, culture, faith].map(|amount| player.generated_income(clamp_i32(amount)));
    Yields {
        gold,
        science,
        culture,
        faith,
        ..Yields::ZERO
    }
}

pub(crate) enum NationalYieldPercent {
    Science,
    Culture,
}

pub(crate) fn national_policy_yield_percent(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    channel: NationalYieldPercent,
) -> i32 {
    let mut rate = 0i64;
    let effects = active_policy_effects(rules, game, actor);
    visit_policy_operations(effects, |count, operation| {
        let amount = match (&channel, count, operation) {
            (
                NationalYieldPercent::Science,
                CityStateCount::Suzerainties,
                Operation::AddPercent(Value::Science(amount)),
            )
            | (
                NationalYieldPercent::Culture,
                CityStateCount::Suzerainties,
                Operation::AddPercent(Value::Culture(amount)),
            ) => amount,
            _ => return,
        };
        rate = rate.saturating_add(i64::from(amount));
    });
    if rate == 0 {
        return 0;
    }
    clamp_i32(rate.saturating_mul(i64::from(live_suzerain_count(game, actor))))
}

fn clamp_i32(amount: i64) -> i32 {
    amount.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}
