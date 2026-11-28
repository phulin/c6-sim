use super::{Condition, Event, Historical, Metric, catalog, grant_callback, record};
use crate::research::{ResearchKey, membership::CivicId};
use crate::{geography, ids::CityId, model::Game, query, research::ResearchKind, rules::Ruleset};

pub(crate) fn city_population_changed(rules: &Ruleset, game: &mut Game, city: CityId) {
    let Some(state) = game.cities.get(city).filter(|state| state.population > 0) else {
        return;
    };
    let owner = state.owner;
    let population = state.population;

    // Early Empire uses the acting player's total. The other rows read the
    // city that dispatched the event, including after a loss of citizens.
    for key in [
        ResearchKey::Civic(CivicId::EarlyEmpire),
        ResearchKey::Civic(CivicId::CivilService),
        ResearchKey::Civic(CivicId::Urbanization),
    ] {
        let Some(entry) = catalog::automatic_entry(rules, ResearchKind::Civic, key) else {
            continue;
        };
        let Some(player) = game
            .players
            .get(owner)
            .filter(|player| entry.kind.can_receive_boost(player, &entry.key))
        else {
            continue;
        };
        let met = match *entry.condition {
            Condition::AtLeast(Metric::CityPopulation, required) => {
                let total: u64 = player
                    .cities
                    .iter()
                    .filter_map(|&city| game.cities.get(city))
                    .filter(|city| city.owner == owner)
                    .map(|city| u64::from(city.population))
                    .sum();
                total >= u64::from(required)
            }
            Condition::AtLeast(Metric::MaximumPopulation, required) => population >= required,
            _ => false,
        };
        if met {
            grant_callback(rules, game, owner, entry);
        }
    }
}

/// A transfer runs population callbacks during placement, but cannot grant Sailing.
pub(crate) fn city_created(rules: &Ruleset, game: &mut Game, city: CityId) {
    let Some(state) = game.cities.get(city) else {
        return;
    };
    let owner = state.owner;

    let coastal = game.board.neighbors(state.plot).into_iter().any(|plot| {
        game.board.get(plot).is_some_and(|tile| {
            {
                query::is_navigable_water(tile)
                    && geography::passable(game, plot)
                    && !geography::is_lake(game, plot)
            }
        })
    });
    if coastal {
        record(game, owner, Event::Occurred(Historical::CoastalCityFounded));
        if let Some(entry) = catalog::automatic_entry(
            rules,
            ResearchKind::Technology,
            crate::research::ResearchKey::Technology(
                crate::research::membership::TechnologyId::Sailing,
            ),
        ) {
            grant_callback(rules, game, owner, entry);
        }
    }
}
