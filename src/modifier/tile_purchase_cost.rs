use super::{CityModifierFacts, recipient::CityModifier};
use crate::{
    ids::{CityId, PlayerId},
    model::Game,
    ordinary_content::active_city_policy_modifiers,
    rules::Ruleset,
};

pub(crate) fn border_tile_purchase_discount(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    owner: PlayerId,
) -> i32 {
    let facts = CityModifierFacts::new(rules, game, city, owner);
    active_city_policy_modifiers(rules, game, owner)
        .filter_map(|modifier| match modifier {
            CityModifier::BorderTileGoldDiscountPercent(adjustment)
                if facts.matches(&adjustment.conditions, None) =>
            {
                Some(adjustment.value)
            }
            _ => None,
        })
        .sum()
}
