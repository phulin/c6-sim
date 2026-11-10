//! One policy eligibility and slot formula for validation and redacted projections.
use super::*;
pub fn policy_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    key: &str,
) -> Result<(), String> {
    let p = game.players.get(actor).ok_or("unknown policy player")?;
    let definition = rules.policies.get(key).ok_or("unknown policy")?;
    if !crate::query::requirements_met(p, &definition.requirements) {
        return Err("policy research or resource requirements unmet".into());
    }
    if !crate::congress::policy_allowed(game, key) {
        return Err("policy blocked by World Congress".into());
    }
    let Some(card) = policy_rule(key) else {
        return if rules.policies.contains_key(key) {
            Ok(())
        } else {
            Err("unknown policy".into())
        };
    };
    if game.world.era < card.min_era || game.world.era > card.max_era {
        return Err("policy outside era range".into());
    }
    if card.dark_age
        && !game
            .systems
            .environment
            .eras
            .get(&actor)
            .is_some_and(|e| e.age == crate::environment::Age::Dark)
    {
        return Err("policy requires a Dark Age".into());
    }
    if card.dramatic_age_only {
        return Err("policy requires the unsupported Dramatic Ages mode".into());
    }
    if card.golden_age {
        return Err("Golden Age cards are dedication effects, not slottable policies".into());
    }
    if let Some(reason) = card.unsupported_reason {
        return Err(format!("unsupported policy: {reason}"));
    }
    if card.civic.is_some_and(|k| !p.civics.contains(k)) {
        return Err("policy civic locked".into());
    }
    if card.government.is_some_and(|k| p.government != k) {
        return Err("policy requires its government".into());
    }
    if card
        .obsolete_by
        .iter()
        .filter_map(|k| policy_rule(k))
        .any(|c| c.civic.is_some_and(|k| p.civics.contains(k)))
    {
        return Err("policy is obsolete".into());
    }
    if let Some(PolicyEffect::LegacyGovernment(government)) = card
        .effects
        .iter()
        .find(|e| matches!(e, PolicyEffect::LegacyGovernment(_)))
        && (p.government == *government
            || !game
                .systems
                .ordinary_content
                .legacy_cards
                .get(&actor)
                .is_some_and(|s| s.contains(key)))
    {
        return Err("legacy policy has not been earned by government building".into());
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyCardStatus {
    pub key: Key,
    pub slot: PolicySlot,
    pub unavailable_reason: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyLoadoutView {
    /// Military, economic, diplomatic, wildcard after all owned slot effects.
    pub slots: [u32; 4],
    pub current: BTreeSet<Key>,
    pub cards: Vec<PolicyCardStatus>,
}
pub fn policy_slots(rules: &Ruleset, game: &Game, actor: PlayerId) -> Result<[u32; 4], String> {
    let p = game.players.get(actor).ok_or("unknown policy player")?;
    let gov = rules
        .governments
        .get(&p.government)
        .ok_or("unknown government")?;
    let extra = crate::civilization::traits::extra_policy_slots(rules, p);
    let kinds = [
        PolicySlot::Military,
        PolicySlot::Economic,
        PolicySlot::Diplomatic,
        PolicySlot::Wildcard,
    ];
    let mut slots = [
        gov.military_slots,
        gov.economic_slots,
        gov.diplomatic_slots,
        gov.wildcard_slots,
    ];
    for i in 0..4 {
        slots[i] = slots[i]
            .saturating_add(extra[i])
            .saturating_add(policy_slot_bonus(game, actor, kinds[i]));
    }
    if crate::civilization::traits::convert_military_slot(rules, p) && slots[0] > 0 {
        slots[0] -= 1;
    }
    if crate::civilization::traits::convert_diplomatic_slots(rules, p) {
        slots[3] = slots[3].saturating_add(slots[2]);
        slots[2] = 0;
    }
    Ok(slots)
}
/// Own-player projection only. No other player's private policy, city or RNG state is exposed.
pub fn policy_loadout(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> Result<PolicyLoadoutView, String> {
    let p = game.players.get(actor).ok_or("unknown policy player")?;
    Ok(PolicyLoadoutView {
        slots: policy_slots(rules, game, actor)?,
        current: p.policies.clone(),
        cards: rules
            .policies
            .iter()
            .map(|(key, card)| PolicyCardStatus {
                key: key.clone(),
                slot: card.slot,
                unavailable_reason: policy_allowed(rules, game, actor, key).err(),
            })
            .collect(),
    })
}
pub fn policy_loadout_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    keys: &[Key],
) -> Result<(), String> {
    let current = &game
        .players
        .get(actor)
        .ok_or("unknown policy player")?
        .policies;
    let unique: BTreeSet<_> = keys.iter().cloned().collect();
    if unique.len() != keys.len() {
        return Err("duplicate policy".into());
    }
    if &unique == current {
        return Err("policies unchanged".into());
    }
    let slots = policy_slots(rules, game, actor)?;
    let mut used = [0u32; 4];
    for key in keys {
        policy_allowed(rules, game, actor, key)?;
        let i = match rules.policies[key].slot {
            PolicySlot::Military => 0,
            PolicySlot::Economic => 1,
            PolicySlot::Diplomatic => 2,
            PolicySlot::Wildcard => 3,
        };
        used[i] += 1;
    }
    let overflow = used[3].saturating_add(
        (0..3)
            .map(|i| used[i].saturating_sub(slots[i]))
            .sum::<u32>(),
    );
    if overflow > slots[3] {
        return Err("government has no matching policy slot".into());
    }
    Ok(())
}
