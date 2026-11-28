//! Owner district quotes and their refresh boundaries.
use crate::{
    civilization::{self, ContentKind},
    ids::*,
    model::{DistrictKind, Game, Player},
    production::ConstructionStatus,
    rules::Ruleset,
    setup::StartEra,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

type Costs = BTreeMap<DistrictKind, i32>;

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
    /// Authored pricing and the pre-cache stock snapshot representation.
    Ready { completed: BTreeMap<PlayerId, u32> },
    /// Current stock Production cost per owner and exact district type, in hundredths.
    Stock {
        costs: BTreeMap<PlayerId, Arc<Costs>>,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Context {
    pub actor: PlayerId,
    pub progress_percent: i32,
    pub completed: u32,
    pub unlocked: BTreeSet<String>,
    pub copies: BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stock_costs: Option<Arc<Costs>>,
}
/// Canonical family, rejecting missing references and cyclic replacement metadata.
pub fn family<'a>(rules: &'a Ruleset, kind: &'a str) -> Option<&'a str> {
    civilization::infrastructure::root(rules, ContentKind::District, kind).ok()
}
impl Context {
    /// Validate imported owner facts once before expanding spatial choices.
    pub fn valid_for(&self, rules: &Ruleset, player: &Player, actor: PlayerId) -> bool {
        if self.actor != actor {
            return false;
        }
        if uses_stock_prices(rules) {
            return self
                .stock_costs
                .as_deref()
                .is_some_and(|costs| valid_costs(rules, costs));
        }
        self.stock_costs.is_none()
            && self.progress_percent
                == crate::city_economy::research_progress_percent(rules, player)
            && unlocked(rules, player).as_ref() == Some(&self.unlocked)
            && self.copies.keys().all(|key| self.unlocked.contains(key))
    }
}

pub(crate) fn uses_stock_prices(rules: &Ruleset) -> bool {
    rules.id == crate::content::STOCK_RULESET_ID
}

struct StockCounts {
    progress_percent: i32,
    available: u64,
    completed: u64,
    copies: BTreeMap<DistrictKind, u64>,
}

impl StockCounts {
    fn new(access: &civilization::ContentAccess<'_>, game: &Game, actor: PlayerId) -> Self {
        let rules = access.rules;
        let player = access.player;
        let religious_convert =
            civilization::traits::has(rules, player, civilization::traits::Trait::ReligiousConvert);
        let types: BTreeSet<_> = rules
            .districts
            .iter()
            .filter(|(kind, def)| {
                def.discount_count
                    && def.population_required > 0
                    && crate::query::research_requirements_met(player, &def.requirements)
                    && access.available(ContentKind::District, kind.as_str())
                    && civilization::complete::validate_new_district_owner(
                        rules,
                        *kind,
                        religious_convert,
                    )
                    .is_ok()
            })
            .map(|(kind, _)| DistrictKind::from(kind))
            .collect();
        let mut completed = 0;
        let mut copies = BTreeMap::new();
        for city in player.cities.iter().filter_map(|id| game.cities.get(*id)) {
            if city.owner != actor {
                continue;
            }
            for district in city
                .districts
                .iter()
                .filter_map(|id| game.districts.get(*id))
            {
                *copies.entry(district.kind.clone()).or_insert(0) += 1;
                completed += u64::from(
                    district.construction == ConstructionStatus::Complete
                        && types.contains(&district.kind),
                );
            }
        }
        Self {
            progress_percent: crate::city_economy::research_progress_percent(rules, player),
            available: types.len() as u64,
            completed,
            copies,
        }
    }

    fn price(
        &self,
        def: &crate::rules::DistrictDef,
        kind: DistrictKind,
        access: &civilization::ContentAccess<'_>,
        speed: u32,
        era: StartEra,
    ) -> i32 {
        let replacement = access.replacement_for(ContentKind::District, kind.as_str());
        let mut copies = self.copies.get(&kind).copied().unwrap_or(0);
        if replacement != kind.as_str() {
            copies += DistrictKind::from_key(replacement)
                .and_then(|replacement| self.copies.get(&replacement))
                .copied()
                .unwrap_or(0);
        }
        let eligible = self.available > 0
            && self.completed >= self.available
            && copies * self.available < self.completed;
        let mut base = i64::from(def.cost) / 100;
        if eligible {
            // Thanh has a stock discount without requiring population. The
            // serialized definition retains the authored price and rules digest.
            let discount = if kind == DistrictKind::Thanh {
                Discount::Ordinary
            } else {
                def.discount
            };
            base = base * (100 - discount.percent()) / 100;
        }
        let progress = if def.research_scaling {
            100 + 9 * i64::from(self.progress_percent)
        } else {
            100
        };
        let researched = base * progress / 100;
        let speed_scaled = researched * i64::from(speed) / 100;
        let era_percent = match era {
            StartEra::Ancient => 100,
            StartEra::Classical => 80,
            StartEra::Medieval => 60,
            StartEra::Renaissance => 40,
            StartEra::Industrial => 20,
            StartEra::Modern => 0,
            StartEra::Atomic => -20,
            StartEra::Information => -40,
        };
        let era_q8 = era_percent * 256 / 100;
        let whole = speed_scaled * era_q8 / 256;
        (whole.clamp(1, i64::from(i32::MAX / 100)) * 100) as i32
    }
}
fn unlocked(rules: &Ruleset, player: &Player) -> Option<BTreeSet<String>> {
    rules
        .districts
        .iter()
        .filter(|(kind, d)| {
            // Cheap research checks first; content access walks replacement ancestry.
            d.discount_count
                && d.requirements
                    .technology
                    .as_ref()
                    .is_none_or(|k| player.technologies.contains(k))
                && d.requirements
                    .civic
                    .as_ref()
                    .is_none_or(|k| player.civics.contains(k))
                && civilization::content_available(
                    rules,
                    player,
                    ContentKind::District,
                    kind.as_str(),
                )
        })
        .map(|(kind, _)| family(rules, kind.as_str()).map(str::to_owned))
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
                    .get(d.kind)
                    .is_some_and(|def| def.discount_count)
                {
                    continue;
                }
                let kind = family(rules, d.kind.as_str())?;
                if families.contains(kind) {
                    *result.entry(kind.to_owned()).or_insert(0u32) += 1;
                }
            }
        }
    }
    Some(result)
}
/// Initialize new games and upgrade the former stock owner-total format.
pub fn initialize(rules: &Ruleset, game: &mut Game) {
    game.systems.district_pricing = match &game.systems.district_pricing {
        State::Uninitialized if uses_stock_prices(rules) => State::Stock {
            costs: BTreeMap::new(),
        },
        State::Uninitialized => State::Ready {
            completed: BTreeMap::new(),
        },
        // A legacy total does not record when each exact type was last priced.
        State::Ready { completed } if uses_stock_prices(rules) && valid_owners(game, completed) => {
            State::Stock {
                costs: BTreeMap::new(),
            }
        }
        _ => return,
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
    if matches!(game.systems.district_pricing, State::Stock { .. }) {
        let replacements = civilization::ReplacementIndex::new(rules, player);
        let access = civilization::ContentAccess::with_replacements(rules, player, &replacements);
        let counts = StockCounts::new(&access, game, actor);
        let speed = crate::environment::speed_percent(game);
        let era = game.world.start_era;
        let quotes = rules
            .districts
            .iter()
            .map(|(kind, def)| {
                (
                    DistrictKind::from(kind),
                    counts.price(def, kind, &access, speed, era),
                )
            })
            .collect();
        if let State::Stock { costs } = &mut game.systems.district_pricing {
            costs.insert(actor, Arc::new(quotes));
        }
        return;
    }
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
pub(crate) fn refresh_type(rules: &Ruleset, game: &mut Game, actor: PlayerId, kind: &DistrictKind) {
    if !matches!(game.systems.district_pricing, State::Stock { .. }) {
        return;
    }
    let Some(player) = game.players.get(actor) else {
        return;
    };
    let Some(def) = rules.districts.get(*kind) else {
        return;
    };
    let replacements = civilization::ReplacementIndex::new(rules, player);
    let access = civilization::ContentAccess::with_replacements(rules, player, &replacements);
    let price = StockCounts::new(&access, game, actor).price(
        def,
        *kind,
        &access,
        crate::environment::speed_percent(game),
        game.world.start_era,
    );
    if let State::Stock { costs } = &mut game.systems.district_pricing
        && let Some(costs) = costs.get_mut(&actor)
    {
        Arc::make_mut(costs).insert(kind.clone(), price);
    }
}

fn valid_owners<T>(game: &Game, owners: &BTreeMap<PlayerId, T>) -> bool {
    owners.len() == game.players.len() && game.players.ids().all(|id| owners.contains_key(&id))
}

fn valid_costs(rules: &Ruleset, costs: &Costs) -> bool {
    costs.len() == rules.districts.len()
        && costs.iter().all(|(kind, price)| {
            rules.districts.contains_key(*kind) && *price > 0 && *price % 100 == 0
        })
}

pub fn validate(game: &Game) -> Result<(), String> {
    match &game.systems.district_pricing {
        State::Ready { completed } if valid_owners(game, completed) => Ok(()),
        State::Stock { costs } if valid_owners(game, costs) => Ok(()),
        State::Uninitialized => Err("uninitialized district pricing history".into()),
        _ => Err("missing or malformed district pricing history".into()),
    }
}

pub(crate) fn validate_against(rules: &Ruleset, game: &Game) -> Result<(), String> {
    validate(game)?;
    match &game.systems.district_pricing {
        State::Ready { .. } if !uses_stock_prices(rules) => Ok(()),
        State::Stock { costs }
            if uses_stock_prices(rules)
                && costs.values().all(|quotes| valid_costs(rules, quotes)) =>
        {
            Ok(())
        }
        _ => Err("missing or malformed district pricing history".into()),
    }
}

pub fn context(rules: &Ruleset, game: &Game, actor: PlayerId) -> Option<Context> {
    if let State::Stock { costs } = &game.systems.district_pricing {
        return Some(Context {
            actor,
            progress_percent: 0,
            completed: 0,
            unlocked: BTreeSet::new(),
            copies: BTreeMap::new(),
            stock_costs: Some(Arc::clone(costs.get(&actor)?)),
        });
    }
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
        stock_costs: None,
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

/// Current owner quote. Production at a placed site uses its separate reservation.
pub fn quote(
    rules: &Ruleset,
    context: &Context,
    start_era: StartEra,
    kind: DistrictKind,
    purchase: bool,
) -> Option<i32> {
    let def = rules.districts.get(kind)?;
    if uses_stock_prices(rules) {
        return context.stock_costs.as_ref()?.get(&kind).copied();
    }
    if !(0..=100).contains(&context.progress_percent) {
        return None;
    }
    let family = family(rules, kind.as_str())?;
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
    // Whole-Production bases truncate both research scaling and the discount
    // before Game Speed is applied. Keep hundredths for fractional custom bases.
    let precision = if def.cost % 100 == 0 { 100 } else { 1 };
    let price = (i64::from(def.cost) / precision) * progress / 100;
    let price = if eligible {
        price * (100 - def.discount.percent()) / 100
    } else {
        price
    };
    Some((price * precision).clamp(0, i64::from(i32::MAX)) as i32)
}
pub fn cost(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    kind: DistrictKind,
    purchase: bool,
) -> Option<i32> {
    let owner = game.cities.get(city)?.owner;
    if let State::Stock { costs } = &game.systems.district_pricing {
        return costs.get(&owner)?.get(&kind).copied();
    }
    quote(
        rules,
        &context(rules, game, owner)?,
        game.world.start_era,
        kind,
        purchase,
    )
}
