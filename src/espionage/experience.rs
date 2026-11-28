//! Promotion offers are sampled once when a choice becomes available.
use super::*;

const STOCK_PROMOTIONS: [Promotion; 17] = [
    Promotion::Technologist,
    Promotion::CatBurglar,
    Promotion::Demolitions,
    Promotion::ConArtist,
    Promotion::GuerillaLeader,
    Promotion::RocketScientist,
    Promotion::Seduction,
    Promotion::Disguise,
    Promotion::Linguist,
    Promotion::Quartermaster,
    Promotion::AceDriver,
    Promotion::SmearCampaign,
    Promotion::CovertAction,
    Promotion::LicenseToKill,
    Promotion::SatchelCharges,
    Promotion::Surveillance,
    Promotion::Polygraph,
];

pub(super) fn all_promotions(rules: &Ruleset, game: &Game, actor: PlayerId) -> bool {
    crate::ordinary_content::active_policy_effects(rules, game, actor)
        .any(|e| e == &crate::ordinary_content::PolicyEffect::AllSpyPromotions)
}

pub(super) fn promotion_choices<'a>(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    spy: &'a Spy,
) -> impl Iterator<Item = Promotion> + 'a {
    let stock = travel::stock(rules);
    let rows = if stock {
        &STOCK_PROMOTIONS
    } else {
        &PROMOTIONS
    };
    let use_all =
        spy.promotion_offers.is_empty() || !stock && all_promotions(rules, game, spy.owner);
    let eligible = spy.promotion_pending
        && spy.promotions.len() < 3
        && if stock {
            game.units
                .get(id)
                .map(|unit| unit.movement)
                .or_else(|| {
                    game.units
                        .unplaced(id)?
                        .readiness
                        .map(|readiness| readiness.movement)
                })
                .is_some_and(|movement| !movement.is_empty())
        } else {
            spy.promotions.len() < usize::from(spy.level)
        };
    rows.iter().copied().filter(move |p| {
        eligible && !spy.promotions.contains(p) && (use_all || spy.promotion_offers.contains(p))
    })
}

fn offer_authored_promotions(game: &mut Game, id: UnitId) {
    let s = &game.systems.espionage.spies[&id];
    if !s.promotion_pending || !s.promotion_offers.is_empty() {
        return;
    }
    let mut available: Vec<_> = PROMOTIONS
        .into_iter()
        .filter(|p| !s.promotions.contains(p))
        .collect();
    let mut offers = Vec::new();
    // Authored games keep an ordinary offer even under Non-State Actors.
    for _ in 0..3.min(available.len()) {
        let index = game.rng.gameplay.below(available.len() as u32).unwrap() as usize;
        offers.push(available.remove(index));
    }
    offers.sort_unstable();
    game.systems
        .espionage
        .spies
        .get_mut(&id)
        .unwrap()
        .promotion_offers = offers;
}

fn offer_stock_promotions(rules: &Ruleset, game: &mut Game, id: UnitId) {
    let spy = &game.systems.espionage.spies[&id];
    if all_promotions(rules, game, spy.owner) {
        game.systems
            .espionage
            .spies
            .get_mut(&id)
            .unwrap()
            .promotion_offers = STOCK_PROMOTIONS.to_vec();
        return;
    }
    let mut available = STOCK_PROMOTIONS.to_vec();
    let mut drawn = Vec::with_capacity(available.len());
    while !available.is_empty() {
        let index = game.rng.gameplay.native_below(available.len() as u16) as usize;
        drawn.push(available.remove(index));
    }
    let history = game
        .systems
        .espionage
        .stock_promotion_selections
        .get(&spy.owner);
    drawn.sort_by_key(|p| {
        history
            .and_then(|counts| counts.get(p))
            .copied()
            .unwrap_or(0)
    });
    drawn.truncate(3);
    game.systems
        .espionage
        .spies
        .get_mut(&id)
        .unwrap()
        .promotion_offers = drawn;
}

// The simulator stores levels above Recruit, so the next native level is level + 1.
pub(super) fn next_threshold(level: u8) -> u32 {
    let native_level = u32::from(level) + 1;
    15 * native_level * (native_level + 1) / 2
}

pub(super) fn award_experience(rules: &Ruleset, game: &mut Game, id: UnitId) {
    let Some(spy) = game.systems.espionage.spies.get_mut(&id) else {
        return;
    };
    if spy.level >= 3 {
        return;
    }
    if travel::stock(rules) {
        if spy.promotion_pending {
            return;
        }
        game.systems
            .espionage
            .stock_experience
            .insert(id, next_threshold(spy.level));
        spy.promotion_pending = true;
        offer_stock_promotions(rules, game, id);
    } else {
        spy.level += 1;
        spy.promotion_pending = true;
        offer_authored_promotions(game, id);
    }
}

fn record_selection(state: &mut State, actor: PlayerId, promotion: Promotion) {
    let count = state
        .stock_promotion_selections
        .entry(actor)
        .or_default()
        .entry(promotion)
        .or_default();
    *count = count.saturating_add(1);
}

pub(super) fn restore_stock_selections(game: &mut Game, id: UnitId) {
    let state = &mut game.systems.espionage;
    let spy = &state.spies[&id];
    let (actor, promotions) = (spy.owner, spy.promotions.clone());
    for promotion in promotions {
        record_selection(state, actor, promotion);
    }
}

pub(super) fn select_promotion(rules: &Ruleset, game: &mut Game, id: UnitId, promotion: Promotion) {
    let state = &mut game.systems.espionage;
    let spy = state.spies.get_mut(&id).unwrap();
    spy.promotions.insert(promotion);
    spy.promotion_offers.clear();
    if travel::stock(rules) {
        // Older snapshots advanced level at award time and only stored the pending choice.
        if state.stock_experience.contains_key(&id) {
            spy.level += 1;
        } else {
            spy.level = spy.level.max(spy.promotions.len() as u8);
            state
                .stock_experience
                .insert(id, next_threshold(spy.level - 1));
        }
        spy.promotion_pending = false;
        let actor = spy.owner;
        record_selection(state, actor, promotion);
    } else {
        spy.promotion_pending = spy.promotions.len() < usize::from(spy.level);
        offer_authored_promotions(game, id);
    }
}

pub(crate) fn initialize(rules: &Ruleset, game: &mut Game, id: UnitId, actor: PlayerId) {
    if game.systems.espionage.spies.contains_key(&id) {
        return;
    }
    let initial_level = crate::civilization::complete::spy_initial_level(game, actor);
    let mut spy = fresh(actor);
    if !travel::stock(rules) {
        spy.level = initial_level;
        spy.promotion_pending = initial_level > 0;
    }
    game.systems.espionage.spies.insert(id, spy);
    if travel::stock(rules) {
        if initial_level > 0 {
            award_experience(rules, game, id);
        }
    } else {
        offer_authored_promotions(game, id);
    }
}
