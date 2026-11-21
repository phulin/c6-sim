//! Approximate GS district prices from public community descriptions.
//! Historical completion totals refresh on research and city membership, not completion.
use crate::{
    civilization::{self, ContentKind},
    ids::*,
    model::{Game, Player},
    rules::Ruleset,
    setup::StartEra,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Installed discount receipt, independent of population capacity and count membership.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Discount {
    #[default]
    None,
    Ordinary,
    Government,
}
impl Discount {
    fn percent(self) -> i64 {
        match self {
            Self::None => 0,
            Self::Ordinary => 40,
            Self::Government => 25,
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub enum State {
    #[default]
    Uninitialized,
    /// Semantic history: valid zero and delayed totals survive restore unchanged.
    Ready { completed: BTreeMap<PlayerId, u32> },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Context {
    pub actor: PlayerId,
    pub progress_percent: i32,
    pub completed: u32,
    pub unlocked: BTreeSet<String>,
    pub copies: BTreeMap<String, u32>,
}
/// Canonical family, rejecting missing references and cyclic replacement metadata.
pub fn family<'a>(rules: &'a Ruleset, kind: &'a str) -> Option<&'a str> {
    let mut current = kind;
    for _ in 0..=rules.unique_content.len() {
        if !rules.districts.contains_key(current) {
            return None;
        }
        let Some(next) = rules
            .unique_content
            .get(current)
            .filter(|u| u.kind == ContentKind::District)
            .and_then(|u| u.replaces.as_deref())
        else {
            return Some(current);
        };
        current = next;
    }
    None
}
impl Context {
    /// Validate imported owner facts once before expanding spatial choices.
    pub fn valid_for(&self, rules: &Ruleset, player: &Player, actor: PlayerId) -> bool {
        self.actor == actor
            && self.progress_percent
                == crate::city_economy::research_progress_percent(rules, player)
            && unlocked(rules, player).as_ref() == Some(&self.unlocked)
            && self.copies.keys().all(|key| self.unlocked.contains(key))
    }
}
fn unlocked(rules: &Ruleset, player: &Player) -> Option<BTreeSet<String>> {
    rules
        .districts
        .iter()
        .filter(|(kind, d)| {
            d.discount_count
                && civilization::content_available(rules, player, ContentKind::District, kind)
                && d.requirements
                    .technology
                    .as_ref()
                    .is_none_or(|k| player.technologies.contains(k))
                && d.requirements
                    .civic
                    .as_ref()
                    .is_none_or(|k| player.civics.contains(k))
        })
        .map(|(kind, _)| family(rules, kind).map(str::to_owned))
        .collect()
}
fn counts(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    families: &BTreeSet<String>,
    completed_only: bool,
) -> Option<BTreeMap<String, u32>> {
    let mut result = BTreeMap::new();
    if let Some(player) = game.players.get(actor) {
        for city in &player.cities {
            let Some(city) = game.cities.get(*city).filter(|c| c.owner == actor) else {
                continue;
            };
            for id in &city.districts {
                let Some(d) = game.districts.get(*id) else {
                    continue;
                };
                if completed_only
                    && d.construction != crate::production::ConstructionStatus::Complete
                {
                    continue;
                }
                if !rules
                    .districts
                    .get(&d.kind)
                    .is_some_and(|def| def.discount_count)
                {
                    continue;
                }
                let kind = family(rules, &d.kind)?;
                if families.contains(kind) {
                    *result.entry(kind.to_owned()).or_insert(0u32) += 1;
                }
            }
        }
    }
    Some(result)
}
/// Explicit initialization for a newly constructed typed fixture; never used on restore.
pub fn initialize(rules: &Ruleset, game: &mut Game) {
    if matches!(game.systems.district_pricing, State::Ready { .. }) {
        return;
    }
    game.systems.district_pricing = State::Ready {
        completed: BTreeMap::new(),
    };
    let owners: Vec<_> = game.players.ids().collect();
    for actor in owners {
        refresh(rules, game, actor);
    }
}
pub fn refresh(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let Some(player) = game.players.get(actor) else {
        return;
    };
    let Some(families) = unlocked(rules, player) else {
        return;
    };
    let Some(counts) = counts(rules, game, actor, &families, true) else {
        return;
    };
    let total = counts.values().copied().sum();
    if let State::Ready { completed } = &mut game.systems.district_pricing {
        completed.insert(actor, total);
    }
}
pub fn validate(game: &Game) -> Result<(), String> {
    let State::Ready { completed } = &game.systems.district_pricing else {
        return Err("uninitialized district pricing history".into());
    };
    if completed.len() != game.players.len()
        || game.players.ids().any(|id| !completed.contains_key(&id))
    {
        return Err("missing or malformed district pricing history".into());
    }
    Ok(())
}
pub fn context(rules: &Ruleset, game: &Game, actor: PlayerId) -> Option<Context> {
    let State::Ready { completed } = &game.systems.district_pricing else {
        return None;
    };
    let player = game.players.get(actor)?;
    let families = unlocked(rules, player)?;
    Some(Context {
        actor,
        progress_percent: crate::city_economy::research_progress_percent(rules, player),
        completed: *completed.get(&actor)?,
        copies: counts(rules, game, actor, &families, false)?,
        unlocked: families,
    })
}
/// One Production in the simulator's hundredths.
pub(crate) const LATE_START_CONSTRUCTION_COST: i32 = 100;

pub(crate) fn uses_late_start_prices(start_era: StartEra) -> bool {
    matches!(
        start_era,
        StartEra::Modern | StartEra::Atomic | StartEra::Information
    )
}

/// New-site price only. Existing sites always use District::construction_cost.
pub fn quote(
    rules: &Ruleset,
    context: &Context,
    start_era: StartEra,
    kind: &str,
    purchase: bool,
) -> Option<i32> {
    let def = rules.districts.get(kind)?;
    if !(0..=100).contains(&context.progress_percent) {
        return None;
    }
    let family = family(rules, kind)?;
    if uses_late_start_prices(start_era) {
        return Some(LATE_START_CONSTRUCTION_COST);
    }
    let copies = u64::from(*context.copies.get(family).unwrap_or(&0));
    let denominator = context.unlocked.len() as u64;
    let completed = u64::from(context.completed);
    let eligible = denominator > 0
        && completed >= denominator
        && context.unlocked.contains(family)
        && copies * denominator < completed
        && (!purchase || copies > 0);
    let progress = if def.research_scaling {
        100 + 9 * i64::from(context.progress_percent)
    } else {
        100
    };
    let price = i64::from(def.cost) * progress / 100;
    let price = if eligible {
        price * (100 - def.discount.percent()) / 100
    } else {
        price
    };
    Some(price.clamp(0, i64::from(i32::MAX)) as i32)
}
pub fn cost(rules: &Ruleset, game: &Game, city: CityId, kind: &str, purchase: bool) -> Option<i32> {
    quote(
        rules,
        &context(rules, game, game.cities.get(city)?.owner)?,
        game.world.start_era,
        kind,
        purchase,
    )
}
