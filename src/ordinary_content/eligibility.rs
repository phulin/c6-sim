//! One policy eligibility and slot formula for validation and redacted projections.
use super::*;
use crate::action_space::{PolicyLoadoutOptions, PolicyOption};
use crate::culture::{self, Class};
use crate::model::GovernmentKind;
use crate::model::{DistrictKind, InstalledPolicies};
#[cfg(test)]
use crate::research::{membership::CivicId, membership::TechnologyId};
use std::cmp::Reverse;

pub(crate) fn city_condition_references_valid(rules: &Ruleset, condition: &CityCondition) -> bool {
    match condition {
        CityCondition::District(key) | CityCondition::NoDistrict(key) => {
            rules.districts.contains_key(*key)
        }
        CityCondition::Building(key) => rules.buildings.contains_key(*key),
        CityCondition::BuildingEither(a, b) => {
            rules.buildings.contains_key(*a) && rules.buildings.contains_key(*b)
        }
        _ => true,
    }
}

pub(crate) fn validate_policy_definition(
    rules: &Ruleset,
    key: PolicyKind,
    policy: &PolicyDef,
) -> Result<(), String> {
    let eligibility = &policy.eligibility;
    if eligibility.min_era > eligibility.max_era
        || eligibility
            .government
            .iter()
            .chain(&eligibility.legacy_government)
            .any(|government| !rules.governments.contains_key(*government))
        || eligibility
            .obsolete_by
            .iter()
            .any(|successor| *successor == key || !rules.policies.contains_key(*successor))
    {
        return Err(format!("invalid policy eligibility: {key}"));
    }
    let district = |key: &DistrictKind| rules.districts.contains_key(*key);
    let building = |key: &crate::model::BuildingKind| rules.buildings.contains_key(*key);
    let selector_valid = |selector: &ProductionSelector| match selector {
        ProductionSelector::Unit(key) => rules.units.contains_key(*key),
        ProductionSelector::Classes(classes, _) => !classes.is_empty(),
        ProductionSelector::ClassesBetween(classes, from, through) => {
            !classes.is_empty() && from <= through
        }
        ProductionSelector::Districts(keys) | ProductionSelector::DistrictsAndBuildings(keys) => {
            !keys.is_empty() && keys.iter().all(district)
        }
        ProductionSelector::Wonders(from, through) => from <= through,
        _ => true,
    };
    if policy.effects.iter().any(|effect| !match effect {
        PolicyEffect::UpgradeGoldDiscount(percent)
        | PolicyEffect::UpgradeResourceDiscount(percent) => (0..=100).contains(percent),
        PolicyEffect::UpgradeCostModifier(modifier) => modifier.discount().is_some(),
        PolicyEffect::TilePurchaseCostModifier(modifier) => modifier.discount().is_some(),
        PolicyEffect::Production(selector, _) => selector_valid(selector),
        PolicyEffect::UnitProduction(modifier) => modifier.is_valid(rules),
        PolicyEffect::WonderProduction(modifier) => modifier.is_valid(),
        PolicyEffect::ItemProduction(modifier) => modifier.is_valid(rules),
        PolicyEffect::PillageRewardModifier(operation) => operation.pillage_reward().is_some(),
        PolicyEffect::SpyOperationModifier(modifier) => modifier.is_valid(),
        PolicyEffect::TourismModifier(modifier) => modifier.is_valid(),
        PolicyEffect::NationalYieldModifier(modifier) => modifier.is_valid(),
        PolicyEffect::BuilderAcquisitionModifier(rule) => rule.is_builder_acquisition_rule(),
        PolicyEffect::CityYieldModifier(rule) => {
            crate::validation::validate_city_policy_rule(rules, rule, true).is_ok()
        }
        PolicyEffect::CityModifier(rule) => {
            crate::validation::validate_city_policy_rule(rules, rule, false).is_ok()
        }
        PolicyEffect::RegionalBuildingModifier {
            building: key,
            rule,
        } => building(key) && rule.regional_building_value().is_some(),
        PolicyEffect::PlotModifier(rule) => {
            crate::validation::validate_plot_policy_rule(rules, rule).is_ok()
        }
        PolicyEffect::TradeResourceModifier(rule) => {
            use crate::modifier::{
                Operation, RecipientCondition, RecipientKind, TradeRouteCondition, Value,
            };

            matches!(
                rule.recipient,
                RecipientKind::TradeRouteOriginPerResource(_)
            ) && matches!(
                rule.conditions.as_slice(),
                [] | [RecipientCondition::TradeRoute(
                    TradeRouteCondition::Domestic | TradeRouteCondition::International
                )]
            ) && !rule.operations.is_empty()
                && rule
                    .operations
                    .iter()
                    .all(|operation| matches!(operation, Operation::Add(Value::Gold(_))))
        }
        PolicyEffect::CombatModifier(modifier) => modifier.is_valid(),
        PolicyEffect::UnitMovementModifier(rule) => rule.is_unit_movement_policy_rule(rules),
        PolicyEffect::UnitGoldMaintenanceModifier(rule) => {
            rule.is_unit_gold_maintenance_rule(rules)
        }
        PolicyEffect::CityYields(condition, _)
        | PolicyEffect::CityYieldPercent(condition, _)
        | PolicyEffect::Housing(condition, _)
        | PolicyEffect::Amenities(condition, _)
        | PolicyEffect::Loyalty(condition, _)
        | PolicyEffect::Growth(condition, _) => city_condition_references_valid(rules, condition),
        PolicyEffect::Adjacency(key, _) | PolicyEffect::BuildingYieldPercent(key, _) => {
            district(key)
        }
        PolicyEffect::DistrictAdjacencyModifier(modifier) => modifier.is_valid(rules),
        PolicyEffect::BuildingYieldModifier(modifier) => modifier.is_valid(rules),
        PolicyEffect::BuildingYields(keys, _) => !keys.is_empty() && keys.iter().all(building),
        PolicyEffect::GreatPersonPointModifier(modifier) => modifier.is_valid(rules),
        PolicyEffect::GreatPeople {
            building: Some(key),
            ..
        }
        | PolicyEffect::FavorPerBuilding(key, _) => building(key),
        PolicyEffect::ImprovementYields(key, _) => rules.improvements.contains_key(*key),
        PolicyEffect::ResourceAccumulation(keys, _) => {
            !keys.is_empty() && keys.iter().all(|key| rules.resources.contains_key(*key))
        }
        PolicyEffect::StrategicResourceIncomeModifier(modifier) => modifier.is_valid(rules),
        PolicyEffect::ClassCombat(classes, _) => !classes.is_empty(),
        _ => true,
    }) {
        return Err(format!("invalid policy effect: {key}"));
    }
    Ok(())
}

pub fn policy_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    key: PolicyKind,
) -> Result<(), String> {
    let p = game.players.get(actor).ok_or("unknown policy player")?;
    PolicyAssessment::new(rules, game, actor, p, None)
        .assess(key, rules.policies.get(key))
        .map_err(PolicyRejection::into_string)
}

/// Borrowed rejection facts keep Boolean catalog scans free of diagnostic allocations.
enum PolicyRejection<'a> {
    Message(&'static str),
    Unsupported(&'a str),
}
impl PolicyRejection<'_> {
    fn into_string(self) -> String {
        match self {
            Self::Message(message) => message.into(),
            Self::Unsupported(reason) => format!("unsupported policy: {reason}"),
        }
    }
}

/// One eligibility owner. Iterating callers supply their existing definitions.
struct PolicyAssessment<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    prerequisites: Option<PolicyPrerequisites<'a>>,
    race_results: [Option<RaceAvailability>; Class::ALL.len()],
}

#[derive(Clone, Copy)]
enum RaceAvailability {
    Open,
    Exhausted,
    ProphetIneligible,
}

impl<'a> PolicyAssessment<'a> {
    fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
        compiled: Option<&'a DecisionRules<'a>>,
    ) -> Self {
        Self {
            rules,
            game,
            actor,
            player,
            prerequisites: compiled
                .and_then(|compiled| compiled.policy_prerequisites(&rules.policies, player)),
            race_results: Default::default(),
        }
    }

    fn check_race(&mut self, class: Class) -> Result<(), PolicyRejection<'static>> {
        let availability = self.race_results[class as usize].get_or_insert_with(|| {
            if !culture::race_is_open(self.game, class) {
                RaceAvailability::Exhausted
            } else if class == Class::Prophet
                && !culture::eligible_to_earn_person(self.rules, self.game, self.actor, class)
            {
                RaceAvailability::ProphetIneligible
            } else {
                RaceAvailability::Open
            }
        });
        match availability {
            RaceAvailability::Open => Ok(()),
            RaceAvailability::Exhausted => Err(PolicyRejection::Message(
                "policy requires an open Great Person race",
            )),
            RaceAvailability::ProphetIneligible => Err(PolicyRejection::Message(
                "policy requires the ability to recruit a Great Prophet",
            )),
        }
    }

    fn assess(
        &mut self,
        key: PolicyKind,
        definition: Option<&'a PolicyDef>,
    ) -> Result<(), PolicyRejection<'a>> {
        self.assess_in_context(key, definition, false)
    }

    fn assess_in_context(
        &mut self,
        key: PolicyKind,
        definition: Option<&'a PolicyDef>,
        carrying: bool,
    ) -> Result<(), PolicyRejection<'a>> {
        let Self {
            rules,
            game,
            actor,
            player: p,
            ..
        } = *self;
        if p.in_anarchy() {
            return Err(PolicyRejection::Message(
                "policy slotting unavailable during anarchy",
            ));
        }
        let definition = definition.ok_or(PolicyRejection::Message("unknown policy"))?;
        let requirements_met = match &self.prerequisites {
            Some(prerequisites) => prerequisites.requirements_met(key),
            None => rules.policies.requirements_met(key, definition, p),
        };
        if !requirements_met {
            return Err(PolicyRejection::Message(
                "policy research or resource requirements unmet",
            ));
        }
        if !carrying {
            if p.policies.has_unassigned_active(key) {
                return Err(PolicyRejection::Message("policy already active"));
            }
            if !crate::congress::policy_allowed(game, key) {
                return Err(PolicyRejection::Message("policy blocked by World Congress"));
            }
        }
        let card = &definition.eligibility;
        if game.world.era < card.min_era || game.world.era > card.max_era {
            return Err(PolicyRejection::Message("policy outside era range"));
        }
        if card.dark_age
            && !game
                .systems
                .environment
                .eras
                .get(&actor)
                .is_some_and(|e| e.age == crate::environment::Age::Dark)
        {
            return Err(PolicyRejection::Message("policy requires a Dark Age"));
        }
        if card.dramatic_age_only {
            return Err(PolicyRejection::Message(
                "policy requires the unsupported Dramatic Ages mode",
            ));
        }
        if card.golden_age {
            return Err(PolicyRejection::Message(
                "Golden Age cards are dedication effects, not slottable policies",
            ));
        }
        if let Some(reason) = &card.unsupported_reason {
            return Err(PolicyRejection::Unsupported(reason));
        }
        if card.government.is_some_and(|k| p.government != Some(k)) {
            return Err(PolicyRejection::Message("policy requires its government"));
        }
        if !carrying
            && match &self.prerequisites {
                Some(prerequisites) => prerequisites.obsolete(&card.obsolete_by),
                None => card
                    .obsolete_by
                    .iter()
                    .any(|&key| rules.policies.successor_civic_completed(key, p)),
            }
        {
            return Err(PolicyRejection::Message("policy is obsolete"));
        }
        if let Some(class) = card.requires_open_great_person_race {
            self.check_race(class)?;
        }
        if let Some(government) = &card.legacy_government
            && (p.government == Some(*government)
                || !game
                    .systems
                    .ordinary_content
                    .legacy_cards
                    .get(&actor)
                    .is_some_and(|s| s.contains(&key)))
        {
            return Err(PolicyRejection::Message(
                "legacy policy has not been earned by government building",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyCardStatus {
    pub key: PolicyKind,
    pub slot: PolicySlot,
    pub unavailable_reason: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyLoadoutView {
    /// Military, economic, diplomatic, wildcard after all owned slot effects.
    pub slots: [u32; 4],
    pub current: BTreeSet<PolicyKind>,
    pub cards: Vec<PolicyCardStatus>,
    pub maximum_cards: usize,
    pub repair_required: bool,
    pub effects_enabled: bool,
    pub policy_quote: Option<crate::government::ConfigurationQuote>,
    /// General rate for an available change of government.
    pub government_quote: Option<crate::government::ConfigurationQuote>,
    /// Eligible destinations currently available for free adoption.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub free_government_destinations: BTreeSet<GovernmentKind>,
}
pub fn policy_slots(rules: &Ruleset, game: &Game, actor: PlayerId) -> Result<[u32; 4], String> {
    policy_slots_at_turn(rules, game, actor, game.turn)
}

const POLICY_SLOT_KINDS: [PolicySlot; 4] = [
    PolicySlot::Military,
    PolicySlot::Economic,
    PolicySlot::Diplomatic,
    PolicySlot::Wildcard,
];

fn government_slot_counts(government: &crate::rules::GovernmentDef) -> [u32; 4] {
    [
        government.military_slots,
        government.economic_slots,
        government.diplomatic_slots,
        government.wildcard_slots,
    ]
}

fn generic_trait_slots(rules: &Ruleset, player: &Player) -> [u32; 4] {
    let mut counts = crate::civilization::traits::extra_policy_slots(rules, player);
    counts[3] -= u32::from(crate::civilization::traits::convert_military_slot(
        rules, player,
    ));
    counts
}

fn wonder_slot_grant(effect: &WonderEffect) -> Option<PolicySlot> {
    match effect {
        WonderEffect::PolicySlot(slot) => Some(*slot),
        _ => None,
    }
}

fn legacy_policy_slot_grants<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &Player,
) -> impl Iterator<Item = PolicySlot> + 'a {
    POLICY_SLOT_KINDS
        .into_iter()
        .zip(generic_trait_slots(rules, player))
        .flat_map(|(slot, count)| std::iter::repeat_n(slot, count as usize))
        .chain(
            wonder_effects(rules, game, actor)
                .filter_map(|(_, _, effect)| wonder_slot_grant(effect)),
        )
}

fn slot_grant_counts(grants: impl IntoIterator<Item = PolicySlot>) -> [u32; 4] {
    let mut counts = [0u32; 4];
    for slot in grants {
        let count = &mut counts[policy_slot_index(slot)];
        *count = count.saturating_add(1);
    }
    counts
}

pub(crate) fn validate_policy_slot_grants(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &Player,
) -> Result<(), String> {
    if let Some(grants) = &player.policy_slot_grants
        && slot_grant_counts(grants.iter().copied())
            != slot_grant_counts(legacy_policy_slot_grants(rules, game, actor, player))
    {
        return Err(format!(
            "player {}: policy slot grants do not match active effects",
            actor.0
        ));
    }
    Ok(())
}

fn policy_slot_grants_mut<'a>(
    rules: &Ruleset,
    game: &'a mut Game,
    actor: PlayerId,
) -> &'a mut Vec<PolicySlot> {
    let player = game.players.get(actor).unwrap();
    if player.policy_slot_grants.is_none() {
        let legacy = legacy_policy_slot_grants(rules, game, actor, player).collect();
        game.players.get_mut(actor).unwrap().policy_slot_grants = Some(legacy);
    }
    game.players
        .get_mut(actor)
        .unwrap()
        .policy_slot_grants
        .as_mut()
        .unwrap()
}

fn wonder_policy_slot_grants<'a>(
    rules: &'a Ruleset,
    wonder: WonderKind,
) -> impl Iterator<Item = PolicySlot> + 'a {
    rules
        .wonders
        .get(wonder)
        .into_iter()
        .flat_map(|def| def.effects.iter().filter_map(wonder_slot_grant))
}

/// Restore grant tracking before the new completed Wonder becomes operational.
pub(crate) fn prepare_wonder_policy_slot_grants(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    wonder: WonderKind,
) {
    if game
        .players
        .get(actor)
        .unwrap()
        .policy_slot_grants
        .is_none()
        && wonder_policy_slot_grants(rules, wonder).next().is_some()
    {
        policy_slot_grants_mut(rules, game, actor);
    }
}

pub(crate) fn register_wonder_policy_slot_grants(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    wonder: WonderKind,
) {
    let mut grants = wonder_policy_slot_grants(rules, wonder).peekable();
    if grants.peek().is_some() {
        policy_slot_grants_mut(rules, game, actor).extend(grants);
    }
}

fn detach_policy_slot_grants(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    mut removed: impl Iterator<Item = PolicySlot>,
) {
    let Some(first) = removed.next() else {
        return;
    };
    let grants = policy_slot_grants_mut(rules, game, actor);
    for slot in std::iter::once(first).chain(removed) {
        // Detaching an effect removes the first matching kind, regardless of its source.
        let index = grants
            .iter()
            .position(|&grant| grant == slot)
            .expect("active Wonder policy slot grant");
        grants.remove(index);
    }
}

pub(crate) fn detach_wonder_policy_slot_grants(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    wonder: WonderKind,
) {
    detach_policy_slot_grants(rules, game, actor, wonder_policy_slot_grants(rules, wonder));
}

pub(crate) fn move_city_policy_slot_grants(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    owner: PlayerId,
    recipient: Option<PlayerId>,
) {
    // Completed stock Wonders register in Buildings table order on ownership change.
    // Other definitions retain deterministic key order and their declared effect order.
    const STOCK_ORDER: [WonderKind; 4] = [
        WonderKind::Alhambra,
        WonderKind::ForbiddenCity,
        WonderKind::PotalaPalace,
        WonderKind::BigBen,
    ];
    let mut wonders: Vec<_> = game
        .world
        .operational_wonders()
        .filter(|&(_, &source)| source == city)
        .map(|(kind, _)| *kind)
        .collect();
    wonders.sort_by_key(|key| {
        STOCK_ORDER
            .iter()
            .position(|stock| stock == key)
            .unwrap_or(STOCK_ORDER.len())
    });
    let grants: Vec<_> = wonders
        .into_iter()
        .flat_map(|wonder| wonder_policy_slot_grants(rules, wonder))
        .collect();
    if grants.is_empty() {
        return;
    }
    detach_policy_slot_grants(rules, game, owner, grants.iter().copied());
    if let Some(recipient) = recipient {
        policy_slot_grants_mut(rules, game, recipient).extend(grants);
    }
}

pub(crate) fn policy_slots_at_turn(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    turn: u32,
) -> Result<[u32; 4], String> {
    let p = game.players.get(actor).ok_or("unknown policy player")?;
    let Some(kind) = p.active_government() else {
        return Ok([0; 4]);
    };
    let gov = rules.governments.get(kind).ok_or("unknown government")?;
    let generic = p.policy_slot_grants.as_ref().map_or_else(
        || slot_grant_counts(legacy_policy_slot_grants(rules, game, actor, p)),
        |grants| slot_grant_counts(grants.iter().copied()),
    );
    let mut slots = government_slot_counts(gov);
    for (slot, extra) in slots.iter_mut().zip(generic) {
        *slot = slot.saturating_add(extra);
    }
    slots[3] = slots[3].saturating_add_signed(crate::congress::government_wildcard_delta_at_turn(
        game, kind, turn,
    ));
    use crate::civilization::traits::{Trait, trait_check};
    let has = trait_check(rules, p);
    if slots[0] > 0 && has(Trait::GoldenLiberty) {
        slots[0] -= 1;
        slots[3] = slots[3].saturating_add(1);
    }
    if slots[2] > 0 && has(Trait::FoundingFathers) {
        slots[3] = slots[3].saturating_add(slots[2]);
        slots[2] = 0;
    }
    Ok(slots)
}

fn policy_slot_order(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<(usize, u32)> {
    let player = game.players.get(actor).unwrap();
    let Some(kind) = player.active_government() else {
        return Vec::new();
    };
    let Some(government) = rules.governments.get(kind) else {
        return Vec::new();
    };
    let mut order: Vec<_> = government_slot_counts(government)
        .into_iter()
        .enumerate()
        .collect();
    let to_group = |kind| (policy_slot_index(kind), 1);
    if let Some(grants) = &player.policy_slot_grants {
        order.extend(grants.iter().copied().map(to_group));
    } else {
        order.extend(legacy_policy_slot_grants(rules, game, actor, player).map(to_group));
    }

    let wildcard_delta = crate::congress::government_wildcard_delta(game, kind);
    if wildcard_delta > 0 {
        order.push((3, wildcard_delta as u32));
    } else {
        let mut removed = wildcard_delta.unsigned_abs();
        for (_, count) in order.iter_mut().filter(|(kind, _)| *kind == 3) {
            let take = (*count).min(removed);
            *count -= take;
            removed -= take;
        }
    }

    if crate::civilization::traits::convert_military_slot(rules, player)
        && let Some((_, count)) = order
            .iter_mut()
            .rev()
            .find(|(kind, count)| *kind == 0 && *count > 0)
    {
        *count -= 1;
        order.push((3, 1));
    }
    if crate::civilization::traits::convert_diplomatic_slots(rules, player) {
        let wildcards = order
            .iter_mut()
            .filter(|(kind, _)| *kind == 2)
            .fold(0u32, |sum, (_, count)| {
                sum.saturating_add(std::mem::take(count))
            });
        order.push((3, wildcards));
    }
    order
}

/// Reconstruct physical slots for old saves and assign new name-only commands.
/// Fill each card's matching slot when available, then use Wildcards.
fn assign_policy_slots(
    rules: &Ruleset,
    slots: [u32; 4],
    keys: impl IntoIterator<Item = PolicyKind>,
) -> [Vec<Option<PolicyKind>>; 4] {
    let mut assigned = Default::default();
    fill_policy_slots(rules, slots, &mut assigned, keys);
    assigned
}

fn fill_policy_slots(
    rules: &Ruleset,
    slots: [u32; 4],
    assigned: &mut [Vec<Option<PolicyKind>>; 4],
    keys: impl IntoIterator<Item = PolicyKind>,
) {
    for key in keys {
        let Some(card) = rules.policies.get(key) else {
            continue;
        };
        let slot = policy_slot_index(card.slot);
        if !slot_policy(&mut assigned[slot], slots[slot], key) && slot != 3 {
            slot_policy(&mut assigned[3], slots[3], key);
        }
    }
}

fn slot_policy(group: &mut Vec<Option<PolicyKind>>, capacity: u32, key: PolicyKind) -> bool {
    if let Some(vacancy) = group.iter_mut().find(|position| position.is_none()) {
        *vacancy = Some(key);
        return true;
    }
    if group.len() < capacity as usize {
        group.push(Some(key));
        return true;
    }
    false
}

pub(crate) fn confirm_policy_loadout(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    keys: &[PolicyKind],
    compiled: Option<&DecisionRules<'_>>,
) -> Result<InstalledPolicies, String> {
    let slots = validated_policy_loadout_slots(rules, game, actor, keys, compiled)?;
    let player = game.players.get(actor).ok_or("unknown policy player")?;
    let mut assigned = previous_policy_slots(rules, &player.policies, slots);
    for card in assigned.iter_mut().flatten() {
        *card = card.filter(|key| keys.contains(key));
    }
    let retained: BTreeSet<_> = assigned.iter().flatten().flatten().copied().collect();
    fill_policy_slots(
        rules,
        slots,
        &mut assigned,
        keys.iter().copied().filter(|key| !retained.contains(key)),
    );
    if assigned.iter().flatten().flatten().count() != keys.len() {
        // A retained card can occupy a Wildcard required by a new selection.
        assigned = assign_policy_slots(rules, slots, keys.iter().copied());
    }
    Ok(InstalledPolicies::from_slots(
        assigned,
        false,
        player.policies.unassigned_active().to_vec(),
    ))
}

pub(crate) fn previous_policy_slots(
    rules: &Ruleset,
    previous: &InstalledPolicies,
    previous_slots: [u32; 4],
) -> [Vec<Option<PolicyKind>>; 4] {
    let mut old = previous
        .slotted_keys()
        .cloned()
        .unwrap_or_else(|| assign_policy_slots(rules, previous_slots, previous));
    for (group, capacity) in old.iter_mut().zip(previous_slots) {
        group.truncate(capacity as usize);
    }
    old
}

pub(crate) fn carry_policy_loadout(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    previous: [Vec<Option<PolicyKind>>; 4],
    mut unassigned_active: Vec<PolicyKind>,
) -> InstalledPolicies {
    let player = game.players.get(actor).unwrap();
    let mut assessment = PolicyAssessment::new(rules, game, actor, player, None);
    let mut assigned: [Vec<_>; 4] = Default::default();
    let mut candidates = previous.map(|old_group| {
        let mut candidates: Vec<_> = old_group
            .into_iter()
            .flatten()
            .filter_map(|key| rules.policies.get(key).map(|card| (key, card)))
            .collect();
        candidates.sort_by_key(|(_, card)| {
            Reverse(
                card.requirements
                    .civic
                    .as_ref()
                    .and_then(|civic| rules.civics.get(&(*civic).into()))
                    .map_or(0, |civic| civic.cost),
            )
        });
        candidates.into_iter()
    });
    let order = policy_slot_order(rules, game, actor);
    let mut vacancies: u64 = order.iter().map(|&(_, count)| u64::from(count)).sum();
    'slots: for (slot, capacity) in order {
        for (key, card) in candidates[slot].by_ref().take(capacity as usize) {
            if vacancies < 2 {
                break 'slots;
            }
            if assessment.assess_in_context(key, Some(card), true).is_ok() {
                assigned[slot].push(Some(key));
                vacancies -= 1;
            } else {
                assigned[slot].push(None);
                unassigned_active.push(key);
            }
        }
    }
    let effects_detached = assigned.iter().flatten().any(Option::is_some);
    if !effects_detached && unassigned_active.is_empty() {
        return InstalledPolicies::default();
    }
    InstalledPolicies::from_slots(assigned, effects_detached, unassigned_active)
}

/// Own-player projection only. No other player's private policy, city or RNG state is exposed.
pub fn policy_loadout(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> Result<PolicyLoadoutView, String> {
    let p = game.players.get(actor).ok_or("unknown policy player")?;
    let slots = policy_slots(rules, game, actor)?;
    let mut assessment = PolicyAssessment::new(rules, game, actor, p, None);
    let cards: Vec<_> = rules
        .policies
        .iter()
        .map(|(key, card)| PolicyCardStatus {
            key,
            slot: card.slot,
            unavailable_reason: assessment
                .assess(key, Some(card))
                .err()
                .map(PolicyRejection::into_string),
        })
        .collect();
    let maximum_cards = maximum_policy_cards(
        slots,
        cards
            .iter()
            .filter(|c| c.unavailable_reason.is_none())
            .map(|c| c.slot),
    );
    let repair_required = policy_repair_required(rules, p, slots, maximum_cards, |key| {
        cards
            .iter()
            .any(|card| card.key == key && card.unavailable_reason.is_none())
    });
    Ok(PolicyLoadoutView {
        slots,
        current: p.policies.iter().collect(),
        cards,
        maximum_cards,
        repair_required,
        effects_enabled: !p.in_anarchy()
            && !p.policies.effects_detached()
            && (p.kind != PlayerKind::Major || installed_policies_fit(rules, p, slots)),
        policy_quote: crate::government::quote_with_repair(
            rules,
            game,
            actor,
            crate::government::ConfigurationKind::Policies,
            repair_required,
        )
        .ok(),
        government_quote: crate::government::quote_with_repair(
            rules,
            game,
            actor,
            crate::government::ConfigurationKind::Government,
            repair_required,
        )
        .ok(),
        free_government_destinations: crate::government::unlocked_government_destinations(
            rules, game, p,
        ),
    })
}
pub(crate) fn policy_loadout_options(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &Player,
    compiled: Option<&DecisionRules<'_>>,
) -> Result<Option<PolicyLoadoutOptions>, String> {
    let slots = policy_slots(rules, game, actor)?;
    let mut assessment = PolicyAssessment::new(rules, game, actor, player, compiled);
    let cards: Vec<_> = rules
        .policies
        .iter()
        .filter(|&(key, card)| assessment.assess(key, Some(card)).is_ok())
        .map(|(key, card)| PolicyOption {
            key,
            slot: card.slot,
        })
        .collect();
    let maximum_cards = maximum_policy_cards(slots, cards.iter().map(|card| card.slot));
    let repair_required = policy_repair_required(rules, player, slots, maximum_cards, |key| {
        cards.iter().any(|card| card.key == key)
    });
    Ok(
        crate::government::policy_change_quote(rules, game, actor, repair_required)
            .ok()
            .and_then(|quote| {
                PolicyLoadoutOptions {
                    slots,
                    cards,
                    current: player.policies.iter().collect(),
                    maximum_cards,
                    quote,
                }
                .selectable()
            }),
    )
}

pub(crate) fn may_replace_policies(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &Player,
    compiled: Option<&DecisionRules<'_>>,
) -> bool {
    // Optional draws only occur once the current loadout is valid. A changed
    // complete loadout must therefore include an eligible new card.
    if !crate::government::policy_change_quote(rules, game, actor, false)
        .is_ok_and(|quote| quote.affordable)
    {
        return false;
    }
    let mut assessment = PolicyAssessment::new(rules, game, actor, player, compiled);
    rules.policies.iter().any(|(key, definition)| {
        !player.policies.contains(key) && assessment.assess(key, Some(definition)).is_ok()
    })
}

fn policy_repair_required(
    rules: &Ruleset,
    player: &Player,
    slots: [u32; 4],
    maximum_cards: usize,
    eligible: impl Fn(PolicyKind) -> bool,
) -> bool {
    player.kind == PlayerKind::Major
        && !player.in_anarchy()
        && (player.policies.effects_detached()
            || player.policies.len() != maximum_cards
            || !player.policies.iter().all(eligible)
            || !installed_policies_fit(rules, player, slots))
}

/// Four-bin maximum matching: typed capacity first, wildcard capacity from the remainder.
pub fn maximum_policy_cards(slots: [u32; 4], cards: impl IntoIterator<Item = PolicySlot>) -> usize {
    let mut counts = [0usize; 4];
    for slot in cards {
        counts[policy_slot_index(slot)] += 1;
    }
    maximum_policy_count(slots, counts)
}
fn policy_slot_index(slot: PolicySlot) -> usize {
    match slot {
        PolicySlot::Military => 0,
        PolicySlot::Economic => 1,
        PolicySlot::Diplomatic => 2,
        PolicySlot::Wildcard => 3,
    }
}

pub(crate) fn validate_policy_slots(
    rules: &Ruleset,
    slots: &[Vec<Option<PolicyKind>>; 4],
) -> Result<(), String> {
    let mut keys = BTreeSet::new();
    for (slot, group) in slots.iter().enumerate() {
        for &key in group.iter().flatten() {
            let card = rules.policies.get(key).ok_or("unknown slotted policy")?;
            if !keys.insert(key) || slot != 3 && policy_slot_index(card.slot) != slot {
                return Err("invalid physical policy slot assignment".into());
            }
        }
    }
    Ok(())
}
fn maximum_policy_count(slots: [u32; 4], counts: [usize; 4]) -> usize {
    let typed: usize = (0..3).map(|i| counts[i].min(slots[i] as usize)).sum();
    typed + (counts.iter().sum::<usize>() - typed).min(slots[3] as usize)
}

pub fn policy_loadout_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    keys: &[PolicyKind],
) -> Result<(), String> {
    policy_loadout_allowed_with_rules(rules, game, actor, keys, None)
}

pub(crate) fn policy_loadout_allowed_with_rules(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    keys: &[PolicyKind],
    compiled: Option<&DecisionRules<'_>>,
) -> Result<(), String> {
    validated_policy_loadout_slots(rules, game, actor, keys, compiled).map(|_| ())
}

fn validated_policy_loadout_slots(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    keys: &[PolicyKind],
    compiled: Option<&DecisionRules<'_>>,
) -> Result<[u32; 4], String> {
    if game.players.get(actor).is_some_and(|p| p.in_anarchy()) {
        return Err("policy slotting unavailable during anarchy".into());
    }
    let player = game.players.get(actor).ok_or("unknown policy player")?;
    let current = &player.policies;
    let unique: BTreeSet<_> = keys.iter().cloned().collect();
    if unique.len() != keys.len() {
        return Err("duplicate policy".into());
    }
    let slots = policy_slots(rules, game, actor)?;
    if !current.effects_detached()
        && current.fits_slots(slots)
        && unique.len() == current.len()
        && unique.iter().copied().eq(current)
    {
        return Err("policies unchanged".into());
    }
    let mut assessment = PolicyAssessment::new(rules, game, actor, player, compiled);
    for &key in keys {
        assessment
            .assess(key, rules.policies.get(key))
            .map_err(PolicyRejection::into_string)?;
    }
    if !policies_fit(
        keys.iter().filter_map(|&key| rules.policies.get(key)),
        keys.len(),
        slots,
    ) {
        return Err("government has no matching policy slot".into());
    }
    let maximum = maximum_policy_cards(
        slots,
        rules
            .policies
            .iter()
            .filter(|&(key, card)| assessment.assess(key, Some(card)).is_ok())
            .map(|(_, c)| c.slot),
    );
    if keys.len() != maximum {
        return Err("policy loadout must be maximum-feasible complete".into());
    }
    Ok(slots)
}

pub(crate) fn policy_loadout_ready(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    compiled: Option<&DecisionRules<'_>>,
) -> bool {
    let Some(p) = game.players.get(actor) else {
        return false;
    };
    if p.kind != PlayerKind::Major || p.in_anarchy() {
        return true;
    }
    let Ok(slots) = policy_slots(rules, game, actor) else {
        return false;
    };
    let mut assessment = PolicyAssessment::new(rules, game, actor, p, compiled);
    if p.policies.effects_detached()
        || !installed_policies_fit(rules, p, slots)
        || p.policies
            .definitions(&rules.policies)
            .any(|(key, definition)| assessment.assess(key, Some(definition)).is_err())
    {
        return false;
    }
    // Ordinary full loadouts need no catalog scan in per-command admission.
    if p.policies.len() as u64 == slots.iter().map(|n| u64::from(*n)).sum::<u64>() {
        return true;
    }
    let current = p.policies.len();
    let mut eligible = [0usize; 4];
    for (key, card) in rules.policies.iter() {
        if assessment.assess(key, Some(card)).is_ok() {
            eligible[policy_slot_index(card.slot)] += 1;
            // A subset's matching rank is a lower bound on the complete catalog.
            // Once it exceeds the current loadout, readiness is already disproven.
            if maximum_policy_count(slots, eligible) > current {
                return false;
            }
        }
    }
    current == maximum_policy_count(slots, eligible)
}

fn installed_policies_fit(rules: &Ruleset, player: &Player, slots: [u32; 4]) -> bool {
    player.policies.fits_slots(slots)
        && policies_fit(
            player
                .policies
                .definitions(&rules.policies)
                .map(|(_, definition)| definition),
            player.policies.len(),
            slots,
        )
}

fn policies_fit<'a>(
    definitions: impl Iterator<Item = &'a PolicyDef>,
    installed: usize,
    slots: [u32; 4],
) -> bool {
    let mut counts = [0; 4];
    for policy in definitions {
        counts[policy_slot_index(policy.slot)] += 1;
    }
    maximum_policy_count(slots, counts) == installed
}

/// Structural overcapacity suspends all benefits; underfull valid cards remain active.
/// Capacity derives only from government/traits/wonders/Congress, never policy effects.
pub fn policy_effects_enabled(rules: &Ruleset, game: &Game, actor: PlayerId) -> bool {
    game.players.get(actor).is_some_and(|p| {
        !p.in_anarchy()
            && !p.policies.effects_detached()
            && (p.policies.is_empty()
                || p.kind != PlayerKind::Major
                || policy_slots(rules, game, actor)
                    .is_ok_and(|slots| installed_policies_fit(rules, p, slots)))
    })
}

/// The policy flag can remain set while its ordinary ongoing modifiers are detached.
pub fn policy_has_active_bit(game: &Game, actor: PlayerId, key: PolicyKind) -> bool {
    game.players.get(actor).is_some_and(|player| {
        player.policies.contains(key) || player.policies.has_unassigned_active(key)
    })
}

/// Keys whose ordinary ongoing effects are enabled and eligible.
pub fn active_policy_keys<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
) -> impl Iterator<Item = PolicyKind> + 'a {
    eligible_policy_definitions(rules, game, actor).map(|(key, _)| key)
}

pub(super) fn eligible_policy_definitions<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
) -> impl Iterator<Item = (PolicyKind, &'a PolicyDef)> + 'a {
    let enabled = policy_effects_enabled(rules, game, actor);
    game.players
        .get(actor)
        .filter(|_| enabled)
        .into_iter()
        .flat_map(move |p| {
            let mut assessment = PolicyAssessment::new(rules, game, actor, p, None);
            p.policies
                .definitions(&rules.policies)
                .filter(move |&(key, definition)| assessment.assess(key, Some(definition)).is_ok())
        })
}

/// Eligible policy sources shared by recipients evaluated against one immutable game.
pub(crate) struct ActivePolicySources<'a> {
    owner: PlayerId,
    definitions: Vec<(PolicyKind, &'a PolicyDef)>,
}

enum PolicyDefinitions<Live, Prepared> {
    Live(Live),
    Prepared(Prepared),
}

impl<Live, Prepared> Iterator for PolicyDefinitions<Live, Prepared>
where
    Live: Iterator,
    Prepared: Iterator<Item = Live::Item>,
{
    type Item = Live::Item;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Live(definitions) => definitions.next(),
            Self::Prepared(definitions) => definitions.next(),
        }
    }
}

impl<'a> ActivePolicySources<'a> {
    pub(crate) fn new(rules: &'a Ruleset, game: &'a Game, owner: PlayerId) -> Self {
        Self {
            owner,
            definitions: eligible_policy_definitions(rules, game, owner).collect(),
        }
    }

    pub(crate) fn definitions<'r: 'p, 'p>(
        rules: &'r Ruleset,
        game: &'r Game,
        owner: PlayerId,
        prepared: Option<&'p ActivePolicySources<'r>>,
    ) -> impl Iterator<Item = (PolicyKind, &'r PolicyDef)> + 'p {
        if let Some(sources) = prepared.filter(|sources| sources.owner == owner) {
            PolicyDefinitions::Prepared(sources.definitions.iter().copied())
        } else {
            PolicyDefinitions::Live(eligible_policy_definitions(rules, game, owner))
        }
    }

    pub(crate) fn effects<'r>(
        rules: &'r Ruleset,
        game: &'r Game,
        owner: PlayerId,
        prepared: Option<&'r ActivePolicySources<'r>>,
    ) -> impl Iterator<Item = &'r PolicyEffect> + 'r {
        Self::definitions(rules, game, owner, prepared)
            .flat_map(|(_, policy)| policy.effects.iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ResourceKind;
    use crate::setup::{GameConfig, new_game};

    fn compile<'r>(rules: &'r Ruleset) -> DecisionRules<'r> {
        DecisionRules::new(rules)
    }

    #[test]
    fn indexed_policy_prerequisites_match_named_eligibility() {
        let mut rules = Ruleset::stock();
        rules.policies = [
            (
                PolicyKind::Discipline,
                PolicyDef {
                    slot: PolicySlot::Military,
                    requirements: Requirements {
                        technology: Some(TechnologyId::Pottery),
                        civic: Some(CivicId::CodeOfLaws),
                        resource: Some(ResourceKind::Iron),
                    },
                    eligibility: PolicyEligibility {
                        government: Some(GovernmentKind::Chiefdom),
                        obsolete_by: vec![PolicyKind::Agoge],
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ),
            (
                PolicyKind::Agoge,
                PolicyDef {
                    requirements: Requirements {
                        technology: Some(TechnologyId::Writing),
                        civic: Some(CivicId::Craftsmanship),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ),
        ]
        .into();
        let mut game = new_game(
            &rules,
            GameConfig {
                width: 20,
                height: 14,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap();
        let actor = game.active_player;
        let compiled = compile(&rules);
        let check = |rules: &Ruleset, game: &Game, compiled: &DecisionRules<'_>, reason| {
            let player = game.players.get(actor).unwrap();
            for carrying in [false, true] {
                let assess = |compiled| {
                    PolicyAssessment::new(rules, game, actor, player, compiled)
                        .assess_in_context(
                            PolicyKind::Discipline,
                            rules.policies.get(PolicyKind::Discipline),
                            carrying,
                        )
                        .map_err(PolicyRejection::into_string)
                };
                let expected = if carrying && reason == Some("policy is obsolete") {
                    None
                } else {
                    reason
                };
                assert_eq!(assess(Some(compiled)), assess(None));
                assert_eq!(assess(Some(compiled)).err().as_deref(), expected);
            }
            assert_eq!(
                policy_loadout_options(rules, game, actor, player, Some(compiled)),
                policy_loadout_options(rules, game, actor, player, None),
            );
            assert_eq!(
                policy_loadout_ready(rules, game, actor, Some(compiled)),
                policy_loadout_ready(rules, game, actor, None),
            );
            let cards = [PolicyKind::Discipline];
            assert_eq!(
                policy_loadout_allowed_with_rules(rules, game, actor, &cards, Some(compiled)),
                policy_loadout_allowed(rules, game, actor, &cards),
            );
        };
        let player = game.players.get_mut(actor).unwrap();
        player.technologies.insert(TechnologyId::Pottery);
        player.technologies.remove(&TechnologyId::Writing);
        player.civics.insert(CivicId::CodeOfLaws);
        player.civics.insert(CivicId::Craftsmanship);
        player.resources.insert(ResourceKind::Iron, 0);
        player.gold.set_cents(100_000);
        player.government = Some(GovernmentKind::Autocracy);
        check(
            &rules,
            &game,
            &compiled,
            Some("policy research or resource requirements unmet"),
        );
        game.players
            .get_mut(actor)
            .unwrap()
            .resources
            .insert(ResourceKind::Iron, 1);
        check(
            &rules,
            &game,
            &compiled,
            Some("policy requires its government"),
        );
        game.players.get_mut(actor).unwrap().government = Some(GovernmentKind::Chiefdom);
        check(&rules, &game, &compiled, Some("policy is obsolete"));
        game.players
            .get_mut(actor)
            .unwrap()
            .policies
            .insert(PolicyKind::Discipline);
        check(&rules, &game, &compiled, Some("policy is obsolete"));
        assert!(!policy_loadout_ready(&rules, &game, actor, Some(&compiled)));
        game.players
            .get_mut(actor)
            .unwrap()
            .policies
            .remove(PolicyKind::Discipline);
        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .remove(&CivicId::Craftsmanship);
        check(&rules, &game, &compiled, None);
        let options = policy_loadout_options(
            &rules,
            &game,
            actor,
            game.players.get(actor).unwrap(),
            Some(&compiled),
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            options.cards,
            [PolicyOption {
                key: PolicyKind::Discipline,
                slot: PolicySlot::Military
            }]
        );

        let bytes = serde_json::to_vec(&game).unwrap();
        let mut game: Game = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(serde_json::to_vec(&game).unwrap(), bytes);
        check(&rules, &game, &compiled, None);

        let mut edited = rules.clone();
        edited.technologies.remove(&TechnologyId::Pottery.into());
        edited.resources.remove(ResourceKind::Iron);
        edited
            .policies
            .insert(PolicyKind::Aesthetics, PolicyDef::default());
        edited
            .policies
            .get_mut(PolicyKind::Agoge)
            .unwrap()
            .requirements
            .civic = Some(CivicId::MilitaryTradition);
        check(&rules, &game, &compiled, None);
        let edited_compiled = compile(&edited);
        check(&edited, &game, &edited_compiled, None);
        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert(CivicId::MilitaryTradition);
        check(&edited, &game, &edited_compiled, Some("policy is obsolete"));
        check(&edited, &game, &compiled, Some("policy is obsolete"));
        check(&rules, &game, &compiled, None);
    }
}
