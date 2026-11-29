//! Policy Tourism terms evaluated at their city or civilization scope.
use super::{
    CityModifierFacts,
    recipient::{CityModifier, CityTourismSource, Modifier, PlayerModifier, PlayerTourismSource},
};
use crate::{
    ids::{CityId, PlayerId},
    model::Game,
    ordinary_content::{ActivePolicySources, TourismSource, active_player_policy_modifiers},
    rules::Ruleset,
};

impl From<CityTourismSource> for TourismSource {
    fn from(source: CityTourismSource) -> Self {
        use CityTourismSource as City;
        match source {
            City::ArtAndArtifacts => Self::ArtAndArtifacts,
            City::Music => Self::Music,
            City::Wonders => Self::Wonders,
            City::NationalParks => Self::NationalParks,
            City::Improvements => Self::Improvements,
            City::Religious => Self::Religious,
            City::Relics => Self::Relics,
            City::SeasideResorts => Self::SeasideResorts,
        }
    }
}

pub(crate) fn policy_city_tourism_percents<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    city: CityId,
    policies: Option<&'a ActivePolicySources<'a>>,
) -> impl Iterator<Item = (CityTourismSource, i32)> + 'a {
    let owned = game
        .cities
        .get(city)
        .is_some_and(|city| city.owner == actor);
    owned.then_some(()).into_iter().flat_map(move |_| {
        let facts = CityModifierFacts::new(rules, game, city, actor);
        ActivePolicySources::definitions(rules, game, actor, policies)
            .flat_map(|(_, definition)| &definition.modifiers)
            .filter_map(move |modifier| match modifier {
                Modifier::City(CityModifier::TourismPercent { scope, adjustment })
                    if facts.matches(&adjustment.conditions, None) =>
                {
                    Some((*scope, adjustment.value))
                }
                _ => None,
            })
    })
}

pub(crate) fn policy_player_tourism_percents<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    applies: impl Fn(PlayerTourismSource) -> bool + 'a,
) -> impl Iterator<Item = i32> + 'a {
    active_player_policy_modifiers(rules, game, actor).filter_map(move |modifier| match *modifier {
        PlayerModifier::TourismPercent { scope, percent } if applies(scope) => Some(percent),
        _ => None,
    })
}
