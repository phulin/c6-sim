use super::recipient::{BuildingCondition, BuildingModifier, Modifier, PlayerModifier};
use crate::{
    civilization::{is_building, is_district},
    culture::Class,
    ids::{CityId, PlayerId},
    model::{BuildingKind, DistrictKind, Game},
    ordinary_content::{active_policy_definitions, city_condition},
    rules::Ruleset,
};
use std::cell::LazyCell;

fn operating_buildings(
    game: &Game,
    actor: PlayerId,
) -> impl Iterator<Item = (CityId, DistrictKind, BuildingKind)> + '_ {
    game.players
        .get(actor)
        .into_iter()
        .flat_map(|player| &player.cities)
        .filter_map(|&id| game.cities.get(id).map(|city| (id, city)))
        .filter(move |(_, city)| city.owner == actor)
        .flat_map(|(city, definition)| definition.districts.iter().map(move |id| (city, id)))
        .filter_map(|(city, id)| game.districts.get(*id).map(|district| (city, district)))
        .flat_map(|(city, district)| {
            district
                .operating_buildings()
                .map(move |building| (city, district.kind, building))
        })
}

/// Add flat policy terms after local modifiers and collect the empire multiplier.
pub(crate) fn apply_great_person_point_policies(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    mut add_points: impl FnMut(Class, i32),
    percent: &mut i32,
) {
    let buildings = LazyCell::new(|| operating_buildings(game, actor).collect::<Vec<_>>());
    for (_, policy) in active_policy_definitions(rules, game, actor) {
        for modifier in &policy.modifiers {
            match modifier {
                Modifier::Player(PlayerModifier::GreatPersonPoints(adjustment))
                    if adjustment.matches_player(game, actor) =>
                {
                    add_points(adjustment.value.class, adjustment.value.hundredths);
                }
                Modifier::Building(BuildingModifier::GreatPersonPoints(adjustment)) => {
                    let count = buildings
                        .iter()
                        .filter(|&&(city, district, building)| {
                            adjustment
                                .conditions
                                .iter()
                                .all(|condition| match *condition {
                                    BuildingCondition::Family(key) => {
                                        is_building(rules, building, key)
                                    }
                                    BuildingCondition::DistrictFamily(key) => {
                                        is_district(rules, district, key)
                                    }
                                    BuildingCondition::City(condition) => {
                                        city_condition(rules, game, city, &condition)
                                    }
                                })
                        })
                        .count();
                    add_points(
                        adjustment.value.class,
                        adjustment.value.hundredths * count as i32,
                    );
                }
                Modifier::Player(PlayerModifier::GreatPersonPointsPercent(adjustment))
                    if adjustment.matches_player(game, actor) =>
                {
                    *percent += adjustment.value;
                }
                _ => {}
            }
        }
    }
}
