//! City-State counts and the policy adjustments applied to recurring national yields.
use super::recipient::{CityStateYield, Modifier, NationalYield, PlayerModifier};
use crate::{
    diplomacy::suzerain,
    ids::PlayerId,
    model::{Game, PlayerKind},
    ordinary_content::ActivePolicySources,
    rules::Ruleset,
    yields::Yields,
};
use std::cell::LazyCell;

pub(crate) fn live_suzerain_count(game: &Game, actor: PlayerId) -> i32 {
    game.players
        .iter()
        .filter(|(id, p)| {
            p.alive && p.kind == PlayerKind::CityState && suzerain(game, *id) == Some(actor)
        })
        .count()
        .min(i32::MAX as usize) as i32
}

fn city_state_yields<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    policies: Option<&'a ActivePolicySources<'a>>,
) -> impl Iterator<Item = CityStateYield> + 'a {
    ActivePolicySources::definitions(rules, game, actor, policies)
        .flat_map(|(_, definition)| &definition.modifiers)
        .filter_map(|modifier| match modifier {
            Modifier::Player(PlayerModifier::CityStateYields(term)) => Some(*term),
            _ => None,
        })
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
    for term in city_state_yields(rules, game, actor, policies) {
        let (total, rate) = match term {
            CityStateYield::GoldPerAssignedEnvoy(rate) => (&mut gold, rate),
            CityStateYield::YieldPerSuzerainty(NationalYield::Gold(rate)) => (&mut gold, rate),
            CityStateYield::YieldPerSuzerainty(NationalYield::Science(rate)) => {
                (&mut science, rate)
            }
            CityStateYield::YieldPerSuzerainty(NationalYield::Culture(rate)) => {
                (&mut culture, rate)
            }
            CityStateYield::YieldPerSuzerainty(NationalYield::Faith(rate)) => (&mut faith, rate),
            _ => continue,
        };
        if rate != 0 {
            let count = if matches!(term, CityStateYield::GoldPerAssignedEnvoy(_)) {
                *assigned_envoys
            } else {
                *suzerainties
            };
            *total = total.saturating_add(i64::from(rate).saturating_mul(count));
        }
    }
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
    let rate =
        city_state_yields(rules, game, actor, None)
            .filter_map(|term| match (&channel, term) {
                (
                    NationalYieldPercent::Science,
                    CityStateYield::SciencePercentPerSuzerainty(rate),
                )
                | (
                    NationalYieldPercent::Culture,
                    CityStateYield::CulturePercentPerSuzerainty(rate),
                ) => Some(i64::from(rate)),
                _ => None,
            })
            .fold(0i64, i64::saturating_add);
    if rate == 0 {
        return 0;
    }
    clamp_i32(rate.saturating_mul(i64::from(live_suzerain_count(game, actor))))
}

fn clamp_i32(amount: i64) -> i32 {
    amount.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}
