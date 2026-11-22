use super::{at_war, city_yields, modifiers, owner_city_yields};
use crate::{
    civilization::{self, complete},
    diplomacy::{CULTURE_SHARE_DIVISOR, cultural_alliance_partner},
    ids::PlayerId,
    model::Game,
    modifier::{Context, Effect, Target},
    ordinary_content, religion,
    research::ResearchKind,
    rules::Ruleset,
    setup::game_difficulty,
    yields::Yields,
};

/// Percentage points applied once to recurring empire Science, never one-off credits.
/// City-local output (including Taruga/Pingala/local Kilwa) is composed first.
pub fn recurring_science_percent(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    let Some(p) = game.players.get(actor) else {
        return 0;
    };
    let context = Context {
        technologies: Some(&p.technologies),
        civics: Some(&p.civics),
        at_war: game.players.ids().any(|id| at_war(game, actor, id)),
        ..Context::default()
    };
    let definitions: i64 = modifiers(rules, game, actor, None)
        .into_iter()
        .filter(|m| m.target == Target::Player && m.condition.matches(&context))
        .filter_map(|m| match m.effect {
            Effect::YieldPercent(y) => Some(i64::from(y.science)),
            _ => None,
        })
        .sum();
    let babylon = if civilization::traits::has(rules, p, civilization::traits::Trait::EnumaAnuEnlil)
    {
        -50
    } else {
        0
    };
    let geneva = if !game
        .diplomacy
        .relations
        .iter()
        .any(|(&k, r)| r.at_war && (k >> 32 == u64::from(actor.0) || k as u32 == actor.0))
        && crate::diplomacy::has_suzerain_ability(
            game,
            actor,
            crate::diplomacy::SuzerainAbility::Geneva,
        ) {
        15
    } else {
        0
    };
    (definitions
        + i64::from(babylon)
        + i64::from(geneva)
        + i64::from(ordinary_content::kilwa_empire_science_percent(
            rules, game, actor,
        ))
        + i64::from(crate::diplomacy::alliance_science_percent(game, actor))
        + i64::from(ordinary_content::policy_empire_science_percent(
            rules, game, actor,
        ))
        + i64::from(game_difficulty::modifiers(game, actor).science_culture_faith))
    .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// Deterministic profile: clamp the aggregate hundredths at zero, apply the additive empire
/// factor once, truncate toward zero, then saturate. No persistent derived ledger.
pub fn apply_recurring_science(science: i64, percent: i32) -> i32 {
    (science
        .max(0)
        .saturating_mul((100i64 + i64::from(percent)).max(0))
        / 100)
        .clamp(0, i64::from(i32::MAX)) as i32
}

/// Additive national recurring Culture policy factor; local border growth is unaffected.
pub fn recurring_culture_percent(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    ordinary_content::policy_empire_culture_percent(rules, game, actor)
        .saturating_add(game_difficulty::modifiers(game, actor).science_culture_faith)
}

/// Clamp aggregate hundredths, apply the national factor once, truncate, then saturate.
pub fn apply_recurring_culture(culture: i64, percent: i32) -> i32 {
    apply_recurring_science(culture, percent)
}

/// Combines national recurring sources with pre-summed city yields in hundredths.
/// Settlement samples both tracks before city accrual. Research credit applies the
/// owner's generation gate, which also governs one-time income.
pub(crate) struct RecurringResearchIncome<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    policy: Yields,
    founder: Yields,
}

impl<'a> RecurringResearchIncome<'a> {
    pub(crate) fn new(rules: &'a Ruleset, game: &'a Game, actor: PlayerId, policy: Yields) -> Self {
        Self {
            rules,
            game,
            actor,
            policy,
            founder: religion::founder_recurring_yields(rules, game, actor),
        }
    }

    pub(crate) fn with_city_total(&self, kind: ResearchKind, city_total: i64) -> i32 {
        let (rules, game, actor) = (self.rules, self.game, self.actor);
        let (civilization, alliance, percent) = match kind {
            ResearchKind::Technology => (
                i64::from(complete::recurring_science(rules, game, actor)),
                0,
                recurring_science_percent(rules, game, actor),
            ),
            ResearchKind::Civic => (
                i64::from(complete::recurring_culture(rules, game, actor)),
                shared_city_culture(rules, game, actor),
                recurring_culture_percent(rules, game, actor),
            ),
        };
        let national = i64::from(research_yield(kind, self.policy))
            + i64::from(research_yield(kind, self.founder))
            + civilization
            + alliance;
        apply_recurring_science(city_total.saturating_add(national), percent)
    }
}

fn shared_city_culture(rules: &Ruleset, game: &Game, actor: PlayerId) -> i64 {
    let Some(partner) = cultural_alliance_partner(game, actor) else {
        return 0;
    };
    let cities: Vec<_> = game
        .players
        .get(partner)
        .into_iter()
        .flat_map(|p| p.cities.iter().copied())
        .filter(|&id| game.cities.get(id).is_some_and(|c| c.owner == partner))
        .collect();
    let subtotal = owner_city_yields(rules, game, partner, &cities)
        .map(|(_, yields)| i64::from(yields.culture))
        .sum::<i64>();
    subtotal.max(0) / i64::from(CULTURE_SHARE_DIVISOR)
}

fn research_yield(kind: ResearchKind, yields: Yields) -> i32 {
    match kind {
        ResearchKind::Technology => yields.science,
        ResearchKind::Civic => yields.culture,
    }
}

fn preview(rules: &Ruleset, game: &Game, actor: PlayerId, kind: ResearchKind) -> i32 {
    let Some(player) = game.players.get(actor) else {
        return 0;
    };
    let city_total = player
        .cities
        .iter()
        .map(|&id| i64::from(research_yield(kind, city_yields(rules, game, id))))
        .sum();
    let policy = ordinary_content::policy_recurring_yields(rules, game, actor);
    let income =
        RecurringResearchIncome::new(rules, game, actor, policy).with_city_total(kind, city_total);
    player.generated_income(income)
}

/// Current recurring Science including national income and modifiers.
/// Upkeep can change the inputs before settlement samples them.
pub fn player_recurring_science(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    preview(rules, game, actor, ResearchKind::Technology)
}

/// Current recurring Culture including national income and modifiers.
/// Upkeep can change the inputs before settlement samples them.
pub fn player_recurring_culture(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    preview(rules, game, actor, ResearchKind::Civic)
}
