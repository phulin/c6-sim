use super::{
    at_war, modifiers, owner_city_yield_facts, owner_city_yields, stock_yield_with_percent,
};
use crate::{
    civilization::{self, complete},
    content::STOCK_RULESET_ID,
    diplomacy::{
        CULTURE_SHARE_DIVISOR, cultural_alliance_partner, stock_alliance_city_culture_share,
    },
    ids::PlayerId,
    model::Game,
    modifier::{Context, Effect, FounderIncome, Target, founder_recurring_income},
    ordinary_content,
    research::{ResearchKind, ResearchWork},
    rules::Ruleset,
    setup::game_difficulty,
    yields::Yields,
};

#[derive(Default)]
struct ResearchModifiers {
    flat_q8: i64,
    percent: i64,
}

fn research_modifiers(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    kind: ResearchKind,
) -> ResearchModifiers {
    let Some(p) = game.players.get(actor) else {
        return ResearchModifiers::default();
    };
    let context = Context {
        technologies: Some(&p.technologies),
        civics: Some(&p.civics),
        at_war: game.players.ids().any(|id| at_war(game, actor, id)),
        ..Context::default()
    };
    let mut result = ResearchModifiers::default();
    let active = modifiers(rules, game, actor, None)
        .into_iter()
        .filter(|m| m.target == Target::Player && m.condition.matches(&context));
    for modifier in active {
        match modifier.effect {
            Effect::FlatYields(y) => {
                result.flat_q8 += stock_source(research_yield(kind, y));
            }
            Effect::YieldPercent(y) => result.percent += i64::from(research_yield(kind, y)),
            _ => {}
        }
    }
    result
}

/// Percentage points applied once to recurring empire Science.
pub fn recurring_science_percent(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    science_percent(
        rules,
        game,
        actor,
        research_modifiers(rules, game, actor, ResearchKind::Technology).percent,
    )
}

fn science_percent(rules: &Ruleset, game: &Game, actor: PlayerId, definitions: i64) -> i32 {
    let Some(p) = game.players.get(actor) else {
        return 0;
    };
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
        + i64::from(authored_difficulty_percent(rules, game, actor)))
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
    let definitions = if rules.id == STOCK_RULESET_ID {
        research_modifiers(rules, game, actor, ResearchKind::Civic).percent
    } else {
        0
    };
    culture_percent(rules, game, actor, definitions)
}

fn culture_percent(rules: &Ruleset, game: &Game, actor: PlayerId, definitions: i64) -> i32 {
    (definitions
        + i64::from(ordinary_content::policy_empire_culture_percent(
            rules, game, actor,
        ))
        + i64::from(authored_difficulty_percent(rules, game, actor)))
    .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

fn authored_difficulty_percent(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    if rules.id == STOCK_RULESET_ID {
        return 0;
    }
    game_difficulty::modifiers(game, actor).science_culture_faith
}

/// Clamp aggregate hundredths, apply the national factor once, truncate, then saturate.
pub fn apply_recurring_culture(culture: i64, percent: i32) -> i32 {
    apply_recurring_science(culture, percent)
}

/// Combines live national modifiers with sampled city and national recurring income.
/// Research credit applies the owner's generation gate.
pub(crate) struct RecurringResearchIncome<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    policy: Yields,
    founder: FounderIncome,
}

impl<'a> RecurringResearchIncome<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        policy: Yields,
        founder: FounderIncome,
    ) -> Self {
        Self {
            rules,
            game,
            actor,
            policy,
            founder,
        }
    }

    pub(crate) fn with_city_total(&self, kind: ResearchKind, city_total: i64) -> ResearchWork {
        let (rules, game, actor) = (self.rules, self.game, self.actor);
        if game
            .players
            .get(actor)
            .is_none_or(|player| player.in_anarchy())
        {
            return ResearchWork::ZERO;
        }
        if rules.id == STOCK_RULESET_ID {
            return self.with_stock_city_total(kind, city_total);
        }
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
            + i64::from(research_yield(kind, self.founder.yields))
            + civilization
            + alliance;
        apply_recurring_science(city_total.saturating_add(national), percent).into()
    }

    fn with_stock_city_total(&self, kind: ResearchKind, city_total_q8: i64) -> ResearchWork {
        let (rules, game, actor) = (self.rules, self.game, self.actor);
        let modifiers = research_modifiers(rules, game, actor, kind);
        let (founder_q8, civilization, percent) = match kind {
            ResearchKind::Technology => (
                self.founder.stock_science_q8,
                complete::recurring_science(rules, game, actor),
                science_percent(rules, game, actor, modifiers.percent),
            ),
            ResearchKind::Civic => (
                self.founder.stock_culture_q8,
                complete::recurring_culture(rules, game, actor),
                culture_percent(rules, game, actor, modifiers.percent),
            ),
        };
        let base = city_total_q8
            .saturating_add(i64::from(founder_q8))
            .saturating_add(stock_source(civilization))
            .saturating_add(stock_source(research_yield(kind, self.policy)))
            .saturating_add(modifiers.flat_q8);
        let percent_q8 = i64::from(percent) * 256;
        let mut rate = stock_yield_with_percent(base, percent_q8);
        if kind.is_civic() && rate != 0 {
            // The alliance expresses the partner's city share as percentage points
            // relative to the recipient's rate before the alliance modifier.
            let share = stock_shared_city_culture(rules, game, actor);
            let alliance_percent = (i128::from(share) * 100 * 256 / i128::from(rate))
                .clamp(i128::from(i64::MIN), i128::from(i64::MAX))
                as i64;
            rate = stock_yield_with_percent(base, percent_q8.saturating_add(alliance_percent));
        }
        ResearchWork::from_raw_q8(rate)
    }
}

fn stock_source(amount: i32) -> i64 {
    crate::model::stock_q8_from_cents(i64::from(amount))
}

fn stock_shared_city_culture(rules: &Ruleset, game: &Game, actor: PlayerId) -> i64 {
    let Some(partner) = cultural_alliance_partner(game, actor) else {
        return 0;
    };
    let Some(player) = game.players.get(partner) else {
        return 0;
    };
    owner_city_yield_facts(rules, game, partner, &player.cities)
        .filter(|(id, _)| {
            game.cities
                .get(*id)
                .is_some_and(|city| city.owner == partner)
        })
        .map(|(_, facts)| stock_alliance_city_culture_share(facts.stock_culture_q8))
        .sum()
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
    let Some(player) = game
        .players
        .get(actor)
        .filter(|player| !player.in_anarchy())
    else {
        return 0;
    };
    let stock = rules.id == STOCK_RULESET_ID;
    let city_total = owner_city_yield_facts(rules, game, actor, &player.cities)
        .map(|(_, facts)| match (stock, kind) {
            (true, ResearchKind::Technology) => i64::from(facts.stock_science_q8),
            (true, ResearchKind::Civic) => i64::from(facts.stock_culture_q8),
            (false, _) => i64::from(research_yield(kind, facts.yields)),
        })
        .sum();
    let policy = ordinary_content::policy_recurring_yields(rules, game, actor);
    let founder = founder_recurring_income(rules, game, actor);
    RecurringResearchIncome::new(rules, game, actor, policy, founder)
        .with_city_total(kind, city_total)
        .hundredths()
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
