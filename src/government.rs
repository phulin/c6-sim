//! Government identity, adoption history and anarchy.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub use crate::model::GovernmentKind;
use crate::rules::{DecisionRules, compiled_governments::GovernmentNames};

mod adoption;

pub use adoption::{FreeGovernmentDestinations, GovernmentHistory};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GovernmentPhase {
    #[default]
    Stable,
    /// Countdown used by authored rules and older snapshots.
    Anarchy { remaining_owner_settlements: u32 },
    /// Stock Anarchy remains active until the owner reaches Culture settlement.
    StockAnarchy { end_turn: u32 },
}
impl crate::model::Player {
    pub fn in_anarchy(&self) -> bool {
        self.government_phase != GovernmentPhase::Stable
    }
    pub fn active_government(&self) -> Option<&str> {
        (!self.in_anarchy() && !self.government.is_empty()).then_some(self.government.as_str())
    }
    pub(crate) fn bind_government_types(&mut self, names: &Arc<GovernmentNames>) {
        self.government.bind(names);
        self.government_history.bind(names);
        for kind in self.last_adopted_government_by_tier.values_mut() {
            kind.bind(names);
        }
        self.free_government_destinations.bind(names);
    }

    pub(crate) fn generated_yields(
        &self,
        mut yields: crate::yields::Yields,
    ) -> crate::yields::Yields {
        if self.in_anarchy() {
            yields.gold = 0;
            yields.faith = 0;
            yields.science = 0;
            yields.culture = 0;
        }
        yields
    }
    /// Newly generated national yield; existing-asset transfers/refunds bypass this filter.
    pub fn generated_income(&self, amount: i32) -> i32 {
        if self.in_anarchy() { 0 } else { amount }
    }
    pub(crate) fn add_generated_gold(&mut self, amount: i32) {
        self.add_generated_gold_saturating(amount);
    }
    pub(crate) fn add_generated_faith(&mut self, ruleset_id: &str, amount: i32) {
        self.faith.credit(ruleset_id, self.generated_income(amount));
    }
    pub(crate) fn add_generated_gold_saturating(&mut self, amount: i32) {
        self.gold
            .add_yield_cents(i64::from(self.generated_income(amount)));
    }
}
pub fn initial_history(name: &str) -> GovernmentHistory {
    let mut history = GovernmentHistory::default();
    history.insert(name.into(), 1);
    history
}
/// Authored Anarchy countdown based on the number of prior adoptions.
pub fn return_duration(prior_adoptions: u32) -> u32 {
    prior_adoptions.saturating_add(2)
}
const STOCK_ANARCHY_DURATION: u32 = 3;
pub fn initial_tier_history(rules: &Ruleset, key: &str) -> BTreeMap<u8, GovernmentKind> {
    rules
        .governments
        .get(key)
        .filter(|d| d.tier > 0)
        .map(|d| BTreeMap::from([(d.tier, key.into())]))
        .unwrap_or_default()
}
pub(crate) struct Adoption<'r> {
    destination: GovernmentKind,
    definition: &'r crate::rules::GovernmentDef,
}

pub(crate) fn adopt(rules: &Ruleset, game: &mut Game, actor: PlayerId, adoption: Adoption<'_>) {
    use crate::ordinary_content::{carry_policy_loadout, policy_slots, previous_policy_slots};

    let capacity = policy_slots(rules, game, actor).unwrap_or_default();
    let p = game.players.get_mut(actor).unwrap();
    let old = std::mem::take(&mut p.policies);
    let previous = previous_policy_slots(rules, &old, capacity);
    let unassigned_active = old.unassigned_active().to_vec();
    let stock = uses_stock_access(rules);
    if stock {
        p.free_configuration = stock_configuration_open(p);
        p.last_government_adoption_turn = Some(game.turn);
        p.last_policy_change_turn = None;
    } else {
        p.free_configuration = false;
    }
    p.free_government_destinations.clear();
    let prior = p.government_history.record_adoption(&adoption.destination);
    p.government_phase = if prior == 0 {
        GovernmentPhase::Stable
    } else if stock {
        GovernmentPhase::StockAnarchy {
            end_turn: game.turn.saturating_add(STOCK_ANARCHY_DURATION),
        }
    } else {
        GovernmentPhase::Anarchy {
            remaining_owner_settlements: return_duration(prior),
        }
    };
    if adoption.definition.tier > 0 {
        p.last_adopted_government_by_tier
            .insert(adoption.definition.tier, adoption.destination.clone());
    }
    p.government = adoption.destination;
    let policies = if p.in_anarchy() {
        crate::model::InstalledPolicies::buffer_slots(&rules.policies, previous, unassigned_active)
    } else {
        carry_policy_loadout(rules, game, actor, previous, unassigned_active)
    };
    game.players.get_mut(actor).unwrap().policies = policies;
    crate::research_boosts::mark(game, actor, crate::research_boosts::Source::Government);
}
pub(crate) fn finish_settlement(game: &mut Game, actor: PlayerId) {
    if let GovernmentPhase::Anarchy {
        remaining_owner_settlements,
    } = &mut game.players.get_mut(actor).unwrap().government_phase
    {
        *remaining_owner_settlements = remaining_owner_settlements.saturating_sub(1);
    }
}
pub(crate) fn restore_finished_countdown(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    if !uses_stock_access(rules)
        && matches!(
            game.players.get(actor).unwrap().government_phase,
            GovernmentPhase::Anarchy {
                remaining_owner_settlements: 0
            }
        )
    {
        restore_government(rules, game, actor);
    }
}

pub(crate) fn expire_stock_anarchy(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> bool {
    if !uses_stock_access(rules) {
        return false;
    }
    let expired = match game.players.get(actor).unwrap().government_phase {
        GovernmentPhase::Stable => false,
        // Older snapshots count this activation as the last suppressed settlement.
        GovernmentPhase::Anarchy {
            remaining_owner_settlements,
        } => remaining_owner_settlements <= 1,
        GovernmentPhase::StockAnarchy { end_turn } => game.turn >= end_turn,
    };
    if expired {
        restore_government(rules, game, actor);
    }
    expired
}

fn restore_government(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let p = game.players.get_mut(actor).unwrap();
    p.government_phase = GovernmentPhase::Stable;
    if uses_stock_access(rules) {
        p.last_government_adoption_turn = Some(game.turn);
    }
    let old = std::mem::take(&mut p.policies);
    if uses_stock_access(rules) {
        grant_policy_configuration(rules, game, actor);
    }
    let previous = old
        .buffered_slots()
        .map_or_else(Default::default, |groups| {
            groups
                .each_ref()
                .map(|group| group.iter().map(Option::as_ref).collect())
        });
    let policies = crate::ordinary_content::carry_policy_loadout(
        rules,
        game,
        actor,
        previous,
        old.unassigned_active().to_vec(),
    );
    game.players.get_mut(actor).unwrap().policies = policies;
    crate::environment::refresh_owner_free_power(rules, game, actor);
}
pub(crate) fn validate(rules: &Ruleset, p: &crate::model::Player, turn: u32) -> Result<(), String> {
    if p.policies
        .unassigned_active()
        .iter()
        .any(|key| !rules.policies.contains_key(key))
    {
        return Err("unknown unassigned active policy".into());
    }
    if let Some(groups) = p.policies.slotted_keys() {
        crate::ordinary_content::validate_policy_slots(rules, groups)?;
    }
    if let Some(groups) = p.policies.buffered_slots() {
        if !p.in_anarchy() || p.policies.effects_detached() {
            return Err("invalid policies buffered for anarchy".into());
        }
        if groups
            .iter()
            .flatten()
            .flatten()
            .any(|key| p.policies.has_unassigned_active(key))
        {
            return Err("buffered policy also has an unassigned active flag".into());
        }
        crate::ordinary_content::validate_policy_slots(
            rules,
            groups
                .each_ref()
                .map(|group| group.iter().map(Option::as_ref).collect()),
        )?;
    }
    if p.kind != crate::model::PlayerKind::Major
        && (p.free_configuration || !p.free_government_destinations.is_empty())
    {
        return Err("nonmajor has political configuration opportunity".into());
    }
    if p.last_policy_change_turn
        .is_some_and(|last| last > turn || p.kind != crate::model::PlayerKind::Major)
    {
        return Err("invalid last policy change turn".into());
    }
    if p.free_government_destinations.iter().any(|key| {
        p.government == key
            || rules.governments.get(key).is_none_or(|government| {
                government
                    .requirements
                    .civic
                    .as_ref()
                    .is_none_or(|civic| !p.civics.contains(civic))
            })
    }) {
        return Err("invalid newly unlocked government destination".into());
    }
    if p.last_government_adoption_turn
        .is_some_and(|last| last > turn || p.kind != crate::model::PlayerKind::Major)
    {
        return Err("invalid last government adoption turn".into());
    }
    if can_lack_government(rules, p) {
        if p.government_history.is_empty()
            && p.last_adopted_government_by_tier.is_empty()
            && p.last_government_adoption_turn.is_none()
            && !p.in_anarchy()
        {
            return Ok(());
        }
        return Err("governmentless faction has government history/transition".into());
    }
    let selected_count = p
        .government_history
        .get_kind(&p.government)
        .copied()
        .unwrap_or(0);
    if selected_count == 0
        || p.government_history.iter().any(|(key, count)| {
            *count == 0 || p.government != key && !rules.governments.contains_key(key)
        })
    {
        return Err("invalid or missing government adoption history".into());
    }
    let selected = rules
        .governments
        .get(p.government.as_str())
        .ok_or("invalid or missing government adoption history")?;
    if p.last_adopted_government_by_tier.iter().any(|(tier, key)| {
        let definition = if key == &p.government {
            Some(selected)
        } else {
            rules.governments.get(key.as_str())
        };
        !(1..=4).contains(tier)
            || definition.is_none_or(|government| government.tier != *tier)
            || key != &p.government && p.government_history.get_kind(key).copied().unwrap_or(0) == 0
    }) || selected.tier > 0
        && p.last_adopted_government_by_tier.get(&selected.tier) != Some(&p.government)
    {
        return Err("invalid or missing tier adoption identity".into());
    }
    if let GovernmentPhase::Anarchy {
        remaining_owner_settlements,
    } = p.government_phase
        && remaining_owner_settlements > return_duration(selected_count.saturating_sub(1))
    {
        return Err("anarchy interval exceeds adoption profile".into());
    }
    if let GovernmentPhase::StockAnarchy { end_turn } = p.government_phase
        && (!uses_stock_access(rules)
            || p.last_government_adoption_turn
                .is_none_or(|adopted| end_turn != adopted.saturating_add(STOCK_ANARCHY_DURATION)))
    {
        return Err("invalid stock anarchy end turn".into());
    }
    if p.in_anarchy()
        && (!p.policies.is_empty() || p.policies.effects_detached() || selected_count < 2)
    {
        return Err("invalid government anarchy state".into());
    }
    Ok(())
}
use crate::{
    ids::{CityId, PlayerId},
    model::{Game, Key},
    rules::{GovernmentAbilities, Ruleset},
};

pub(crate) fn abilities<'a>(
    rules: &'a Ruleset,
    game: &Game,
    actor: PlayerId,
) -> Option<&'a GovernmentAbilities> {
    rules
        .governments
        .get(game.players.get(actor)?.active_government()?)
        .map(|g| &g.abilities)
}
pub(crate) fn city_culture(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let Some(a) = abilities(rules, game, c.owner) else {
        return 0;
    };
    if a.culture_per_specialty_district == 0 {
        return 0;
    }
    a.culture_per_specialty_district
        .saturating_mul(crate::ordinary_content::specialty_district_count(rules, game, city) as i32)
}
pub(crate) fn city_production_percent(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let Some(a) = abilities(rules, game, c.owner) else {
        return 0;
    };
    if a.production_percent_per_district == 0 {
        return 0;
    }
    let count = c
        .districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .filter(|d| {
            crate::production::district_operational(d)
                && a.production_districts.iter().any(|kind| {
                    crate::civilization::is_kind(
                        rules,
                        crate::civilization::ContentKind::District,
                        d.kind.as_str(),
                        kind.as_str(),
                    )
                })
        })
        .count() as i32;
    a.production_percent_per_district.saturating_mul(count)
}
pub(crate) fn city_yields(rules: &Ruleset, game: &Game, city: CityId) -> crate::yields::Yields {
    let Some(c) = game.cities.get(city) else {
        return crate::yields::Yields::ZERO;
    };
    let Some(a) = abilities(rules, game, c.owner) else {
        return crate::yields::Yields::ZERO;
    };
    let mut y = if a.government_building_yields == crate::yields::Yields::ZERO {
        crate::yields::Yields::ZERO
    } else {
        a.government_building_yields.scale_percent(
            crate::ordinary_content::government_building_count(rules, game, city)
                .saturating_mul(100),
        )
    };
    if c.governor.is_some() {
        y += a
            .governor_citizen_yields
            .scale_percent((c.population as i32).saturating_mul(100));
    }
    y
}
pub(crate) fn purchase_discount(rules: &Ruleset, game: &Game, actor: PlayerId, faith: bool) -> i32 {
    abilities(rules, game, actor).map_or(0, |a| {
        if faith {
            a.faith_purchase_discount
        } else {
            a.gold_purchase_discount
        }
    })
}
pub(crate) fn tourism_percent(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    abilities(rules, game, actor).map_or(0, |a| a.tourism_percent)
}

pub(crate) fn unit_combat_strength(rules: &Ruleset, game: &Game, unit: crate::ids::UnitId) -> i32 {
    let Some(u) = game.units.get(unit) else {
        return 0;
    };
    let Some(def) = rules.units.get(u.kind.as_str()) else {
        return 0;
    };
    abilities(rules, game, u.owner)
        .and_then(|a| a.unit_combat.as_ref())
        .filter(|effect| {
            effect.classes.contains(&def.class)
                && !effect.excluded_units.iter().any(|key| u.kind == *key)
        })
        .map_or(0, |effect| effect.strength)
}

/// Price curve for government adoption in authored rulesets.
/// Values are hundredths of Gold; no purchase discounts apply.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigurationPricing {
    pub base_gold: i32,
    pub per_completed_civic_gold: i32,
}
impl Default for ConfigurationPricing {
    fn default() -> Self {
        Self {
            base_gold: 10_000,
            per_completed_civic_gold: 500,
        }
    }
}

/// Paid policy unlock price in hundredths of Gold. The first turn after a
/// confirmed change has zero elapsed decay turns.
pub fn paid_policy_unlock_cost(
    speed_percent: u32,
    research_completion_percent: i32,
    elapsed_turns: u32,
) -> Result<i32, String> {
    // Maximum, decrease per turn, and minimum in whole Gold.
    let (maximum, drop, minimum) = match speed_percent {
        50 => (50, 5, 10),
        67 => (75, 10, 15),
        0 | 100 => (100, 10, 20),
        150 => (150, 15, 30),
        300 => (300, 30, 60),
        _ => return Err("Game Speed does not support paid policy unlocks".into()),
    };
    let increase = 100 + 9 * i64::from(research_completion_percent.clamp(0, 100));
    let scale = |gold| gold * increase / 100;
    let price = (scale(maximum) - scale(drop) * i64::from(elapsed_turns)).max(scale(minimum));
    Ok((price / 5 * 500) as i32)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConfigurationKind {
    Government,
    Policies,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigurationQuote {
    pub gold_cost: i32,
    pub affordable: bool,
    pub free_opportunity: bool,
    pub repair_required: bool,
}
/// Pure widened evaluator. Distinct completed identities exclude repeat-cycle counters.
pub fn paid_configuration_cost(
    pricing: &ConfigurationPricing,
    completed_civics: usize,
    speed_percent: u32,
) -> Result<i32, String> {
    if pricing.base_gold < 0 || pricing.per_completed_civic_gold < 0 {
        return Err("negative political configuration pricing".into());
    }
    let speed = if speed_percent == 0 {
        100
    } else {
        speed_percent
    };
    let amount = (pricing.base_gold as u128
        + pricing.per_completed_civic_gold as u128 * completed_civics as u128)
        * u128::from(speed);
    i32::try_from(amount.div_ceil(100))
        .map_err(|_| "political configuration price exceeds supported treasury".into())
}
/// General government or policy price. In the stock rules this reports the price
/// of unlocking a locked policy loadout. Use `policy_unlock_quote` for purchase eligibility
/// and `government_configuration_quote` for a specific government.
pub fn configuration_quote(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    kind: ConfigurationKind,
) -> Result<ConfigurationQuote, String> {
    let repair = !crate::ordinary_content::policy_loadout_ready(rules, game, actor, None);
    quote_with_repair(rules, game, actor, kind, repair)
}
/// Quote for adopting a particular eligible government.
pub fn government_configuration_quote(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    destination: &str,
) -> Result<ConfigurationQuote, String> {
    government_configuration_quote_with_rules(rules, game, actor, destination, None)
}

pub(crate) fn government_configuration_quote_with_rules(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    destination: &str,
    compiled: Option<&DecisionRules<'_>>,
) -> Result<ConfigurationQuote, String> {
    let p = game
        .players
        .get(actor)
        .ok_or("unknown configuration player")?;
    prepare_adoption(rules, game, actor, p, destination, compiled).map(|(_, quote)| quote)
}

pub(crate) fn prepare_adoption<'r>(
    rules: &'r Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &crate::model::Player,
    destination: &str,
    compiled: Option<&DecisionRules<'_>>,
) -> Result<(Adoption<'r>, ConfigurationQuote), String> {
    let (key, government) = rules
        .governments
        .get_key_value(destination)
        .ok_or("unknown government")?;
    let destination = GovernmentKind::in_catalog(key, game.systems.government_names.as_ref());
    if player.in_anarchy() || !destination_available(player, &destination, government) {
        return Err("government unavailable".into());
    }
    let repair = !crate::ordinary_content::policy_loadout_ready(rules, game, actor, compiled);
    let quote = adoption_quote(rules, game, player, repair, || {
        player
            .free_government_destinations
            .contains_kind(&destination)
    })?;
    Ok((
        Adoption {
            destination,
            definition: government,
        },
        quote,
    ))
}

pub(crate) fn government_options(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &crate::model::Player,
    compiled: Option<&DecisionRules<'_>>,
) -> Vec<(Key, ConfigurationQuote)> {
    let repair = !crate::ordinary_content::policy_loadout_ready(rules, game, actor, compiled);
    rules
        .governments
        .iter()
        .filter_map(|(key, government)| {
            if !destination_available(player, key.as_str(), government) {
                return None;
            }
            let quote = adoption_quote(rules, game, player, repair, || {
                player.free_government_destinations.contains(key)
            })
            .ok()?;
            quote.affordable.then(|| (key.clone(), quote))
        })
        .collect()
}

pub(crate) fn has_affordable_government_destination(
    rules: &Ruleset,
    game: &Game,
    player: &crate::model::Player,
) -> bool {
    rules.governments.iter().any(|(key, government)| {
        destination_available(player, key.as_str(), government)
            && adoption_quote(rules, game, player, false, || {
                player.free_government_destinations.contains(key)
            })
            .is_ok_and(|quote| quote.affordable)
    })
}

pub(crate) fn can_lack_government(rules: &Ruleset, p: &crate::model::Player) -> bool {
    use crate::model::PlayerKind;
    p.government.is_empty()
        && (matches!(p.kind, PlayerKind::Barbarian | PlayerKind::FreeCities)
            || uses_stock_access(rules) && p.kind == PlayerKind::Major)
}

pub(crate) fn uses_stock_access(rules: &Ruleset) -> bool {
    rules.id == crate::content::STOCK_RULESET_ID
}

fn require_configuration_player(p: &crate::model::Player) -> Result<(), String> {
    if p.kind != crate::model::PlayerKind::Major || p.in_anarchy() {
        return Err("political configuration unavailable".into());
    }
    Ok(())
}

fn stock_configuration_open(p: &crate::model::Player) -> bool {
    // Earlier snapshots kept the unlock from a civic in the eligible destination set.
    p.free_configuration || !p.free_government_destinations.is_empty()
}

fn stock_adoption_available(p: &crate::model::Player, turn: u32) -> Result<(), String> {
    if p.last_government_adoption_turn == Some(turn) {
        return Err("government has already changed this turn".into());
    }
    if !p.government.is_empty() && !stock_configuration_open(p) {
        return Err("unlock policies before changing government".into());
    }
    Ok(())
}

fn adoption_quote(
    rules: &Ruleset,
    game: &Game,
    player: &crate::model::Player,
    repair: bool,
    free_destination: impl FnOnce() -> bool,
) -> Result<ConfigurationQuote, String> {
    require_configuration_player(player)?;
    if uses_stock_access(rules) {
        stock_adoption_available(player, game.turn)?;
        return Ok(make_quote(player, 0, true, repair));
    }
    authored_government_quote(rules, game, player, free_destination(), repair)
}

pub(crate) fn quote_with_repair(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    kind: ConfigurationKind,
    repair: bool,
) -> Result<ConfigurationQuote, String> {
    let p = game
        .players
        .get(actor)
        .ok_or("unknown configuration player")?;
    require_configuration_player(p)?;
    match kind {
        ConfigurationKind::Government if uses_stock_access(rules) => {
            stock_adoption_available(p, game.turn)?;
            Ok(make_quote(p, 0, true, repair))
        }
        ConfigurationKind::Government => authored_government_quote(rules, game, p, false, repair),
        ConfigurationKind::Policies => policy_price(rules, game, actor, p, repair),
    }
}

/// The paid Unlock Policies decision, when there is an access lock to remove.
/// The quote includes affordability so callers can display a disabled purchase.
pub fn policy_unlock_quote(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> Result<ConfigurationQuote, String> {
    policy_unlock_quote_with_rules(rules, game, actor, None)
}

pub(crate) fn policy_unlock_quote_with_rules(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    compiled: Option<&DecisionRules<'_>>,
) -> Result<ConfigurationQuote, String> {
    if !uses_stock_access(rules) {
        return Err("explicit Unlock Policies is unavailable in this ruleset".into());
    }
    let p = game
        .players
        .get(actor)
        .ok_or("unknown configuration player")?;
    require_configuration_player(p)?;
    if p.government.is_empty() || stock_configuration_open(p) {
        return Err("political configuration already unlocked".into());
    }
    let repair = !crate::ordinary_content::policy_loadout_ready(rules, game, actor, compiled);
    let quote = policy_price(rules, game, actor, p, repair)?;
    if quote.gold_cost == 0 {
        return Err("paid Unlock Policies is unnecessary".into());
    }
    Ok(quote)
}

pub(crate) fn policy_change_quote(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    repair: bool,
) -> Result<ConfigurationQuote, String> {
    let p = game
        .players
        .get(actor)
        .ok_or("unknown configuration player")?;
    require_configuration_player(p)?;
    if uses_stock_access(rules) {
        if p.government.is_empty() {
            return Err("select a government before setting policies".into());
        }
        if p.last_policy_change_turn == Some(game.turn) {
            return Err("policies have already changed this turn".into());
        }
    }
    let quote = policy_price(rules, game, actor, p, repair)?;
    if uses_stock_access(rules) && quote.gold_cost > 0 {
        return Err("unlock policies before changing the policy loadout".into());
    }
    Ok(quote)
}

pub(crate) fn policy_confirmation_blocked(
    rules: &Ruleset,
    p: &crate::model::Player,
    turn: u32,
) -> bool {
    uses_stock_access(rules) && (p.government.is_empty() || p.last_policy_change_turn == Some(turn))
}

pub(crate) fn confirm_policy_change(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let p = game.players.get_mut(actor).unwrap();
    p.last_policy_change_turn = Some(game.turn);
    if !uses_stock_access(rules) {
        p.free_configuration = false;
    }
}

fn policy_price(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    p: &crate::model::Player,
    repair: bool,
) -> Result<ConfigurationQuote, String> {
    let stock = uses_stock_access(rules);
    let access_open = if stock {
        stock_configuration_open(p)
    } else {
        p.free_configuration
    };
    let free = access_open
        || repair
        || stock
            && crate::ordinary_content::policy_slots(rules, game, actor).is_ok_and(|slots| {
                (p.policies.len() as u64) < slots.into_iter().map(u64::from).sum()
            });
    let cost = if free {
        0
    } else {
        let elapsed_turns = p
            .last_policy_change_turn
            .map_or(0, |last| game.turn.saturating_sub(last).saturating_sub(1));
        paid_policy_unlock_cost(
            crate::environment::speed_percent(game),
            crate::city_economy::research_progress_percent(rules, p),
            elapsed_turns,
        )?
    };
    Ok(make_quote(p, cost, access_open, repair))
}

fn authored_government_quote(
    rules: &Ruleset,
    game: &Game,
    p: &crate::model::Player,
    free_adoption: bool,
    repair: bool,
) -> Result<ConfigurationQuote, String> {
    let free = p.free_configuration || free_adoption;
    let cost = if free {
        0
    } else {
        paid_configuration_cost(
            &rules.political_configuration_pricing,
            p.civics.len(),
            crate::environment::speed_percent(game),
        )?
    };
    Ok(make_quote(p, cost, free, repair))
}

fn make_quote(
    p: &crate::model::Player,
    gold_cost: i32,
    free_opportunity: bool,
    repair_required: bool,
) -> ConfigurationQuote {
    ConfigurationQuote {
        gold_cost,
        affordable: gold_cost == 0 || p.gold.cents() >= gold_cost,
        free_opportunity,
        repair_required,
    }
}
fn destination_available<K: ?Sized>(
    player: &crate::model::Player,
    key: &K,
    government: &crate::rules::GovernmentDef,
) -> bool
where
    GovernmentKind: PartialEq<K>,
{
    !player.government.eq(key) && crate::query::requirements_met(player, &government.requirements)
}
pub(crate) fn unlocked_government_destinations(
    rules: &Ruleset,
    game: &Game,
    player: &crate::model::Player,
) -> BTreeSet<Key> {
    if require_configuration_player(player).is_err() {
        return BTreeSet::new();
    }
    if uses_stock_access(rules) {
        if stock_adoption_available(player, game.turn).is_err() {
            return BTreeSet::new();
        }
        return rules
            .governments
            .iter()
            .filter(|(key, government)| destination_available(player, key.as_str(), government))
            .map(|(key, _)| key.clone())
            .collect();
    }
    player
        .free_government_destinations
        .iter()
        .filter(|key| {
            rules
                .governments
                .get(*key)
                .is_some_and(|government| destination_available(player, *key, government))
        })
        .map(Key::from)
        .collect()
}
pub(crate) fn open_new_governments(
    rules: &Ruleset,
    p: &mut crate::model::Player,
    civic: &str,
    names: Option<&Arc<GovernmentNames>>,
) {
    if uses_stock_access(rules) {
        return;
    }
    for (key, government) in &rules.governments {
        if government.requirements.civic.as_deref() == Some(civic) {
            let destination = GovernmentKind::in_catalog(key, names);
            if destination_available(p, &destination, government) {
                p.free_government_destinations.insert_kind(destination);
            }
        }
    }
}
pub(crate) fn clear_configuration_access(p: &mut crate::model::Player) {
    p.free_configuration = false;
    p.free_government_destinations.clear();
}

pub(crate) fn settle_civic_access(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    // Called once per player per world turn, before the civic earns its Culture.
    if !uses_stock_access(rules) {
        return;
    }
    let environment = &game.systems.environment;
    let new_age = environment.world_era_started == game.turn
        && environment
            .eras
            .get(&actor)
            .is_some_and(|era| era.age != crate::environment::Age::Normal);
    if new_age
        || game
            .players
            .get(actor)
            .unwrap()
            .civic_research
            .selected
            .is_none()
    {
        open_configuration(game, actor);
    }
}

pub(crate) fn open_configuration(game: &mut Game, actor: PlayerId) {
    if let Some(p) = game.players.get_mut(actor)
        && p.kind == crate::model::PlayerKind::Major
    {
        p.free_configuration = true;
    }
}
pub(crate) fn grant_policy_configuration(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    open_configuration(game, actor);
    if uses_stock_access(rules) {
        let p = game.players.get_mut(actor).unwrap();
        p.last_policy_change_turn = None;
    }
}

/// Government-specific modifiers open access on addition and removal. Generic
/// grants open access when they add slots, including acquisition of a Wonder.
pub(crate) fn slots_changed(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    previous: Option<[u32; 4]>,
    government_specific: bool,
) {
    let current = crate::ordinary_content::policy_slots(rules, game, actor).ok();
    if previous == current {
        return;
    }
    let capacity = |slots: [u32; 4]| slots.into_iter().map(u64::from).sum::<u64>();
    if !uses_stock_access(rules)
        || government_specific
        || current.map_or(0, capacity) > previous.map_or(0, capacity)
    {
        grant_policy_configuration(rules, game, actor);
    }
}
