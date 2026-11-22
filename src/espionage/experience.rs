//! Promotion offers are sampled once when a choice becomes available.
use super::*;

pub(super) fn all_promotions(rules: &Ruleset, game: &Game, actor: PlayerId) -> bool {
    crate::ordinary_content::active_policy_effects(rules, game, actor)
        .any(|e| e == &crate::ordinary_content::PolicyEffect::AllSpyPromotions)
}

pub(super) fn promotion_choices(
    spy: &Spy,
    unrestricted: bool,
) -> impl Iterator<Item = Promotion> + '_ {
    PROMOTIONS.into_iter().filter(move |p| {
        spy.promotion_pending
            && spy.promotions.len() < 3
            && spy.promotions.len() < usize::from(spy.level)
            && !spy.promotions.contains(p)
            && (unrestricted || spy.promotion_offers.is_empty() || spy.promotion_offers.contains(p))
    })
}

fn offer_promotions(game: &mut Game, id: UnitId) {
    let s = &game.systems.espionage.spies[&id];
    if !s.promotion_pending || !s.promotion_offers.is_empty() {
        return;
    }
    let mut available: Vec<_> = PROMOTIONS
        .into_iter()
        .filter(|p| !s.promotions.contains(p))
        .collect();
    let mut offers = BTreeSet::new();
    // Generate the ordinary offer even under Non-State Actors so switching policies cannot reroll it.
    for _ in 0..3.min(available.len()) {
        let index = game.rng.gameplay.below(available.len() as u32).unwrap() as usize;
        offers.insert(available.remove(index));
    }
    game.systems
        .espionage
        .spies
        .get_mut(&id)
        .unwrap()
        .promotion_offers = offers;
}

pub(super) fn award_experience(game: &mut Game, id: UnitId) {
    let Some(spy) = game.systems.espionage.spies.get_mut(&id) else {
        return;
    };
    if spy.level == 3 {
        return;
    }
    spy.level += 1;
    spy.promotion_pending = true;
    offer_promotions(game, id);
}

pub(super) fn select_promotion(game: &mut Game, id: UnitId, promotion: Promotion) {
    let spy = game.systems.espionage.spies.get_mut(&id).unwrap();
    spy.promotions.insert(promotion);
    spy.promotion_pending = spy.promotions.len() < usize::from(spy.level);
    spy.promotion_offers.clear();
    offer_promotions(game, id);
}

pub(crate) fn initialize(game: &mut Game, id: UnitId, actor: PlayerId) {
    if game.systems.espionage.spies.contains_key(&id) {
        return;
    }
    let mut spy = fresh(actor);
    spy.level = crate::civilization::complete::spy_initial_level(game, actor);
    spy.promotion_pending = spy.level > 0;
    game.systems.espionage.spies.insert(id, spy);
    offer_promotions(game, id);
}
