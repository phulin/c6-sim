use super::Operation;
use crate::{
    civilization::{ContentKind, is_kind},
    culture::Class,
    ids::PlayerId,
    model::{District, Game, Key},
    ordinary_content::{PolicyEffect, active_policy_effects},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GreatPersonPointRecipient {
    Player,
    /// Pays the owner once for each operating building in this replacement family.
    PlayerPerOperatingBuildingFamily(Key),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GreatPersonPointModifier {
    pub recipient: GreatPersonPointRecipient,
    pub operation: Operation,
}

impl GreatPersonPointModifier {
    pub(crate) fn is_valid(&self, rules: &Ruleset) -> bool {
        self.operation.great_person_points().is_some()
            && self
                .building_family()
                .is_none_or(|key| rules.buildings.contains_key(key))
    }

    fn building_family(&self) -> Option<&str> {
        match &self.recipient {
            GreatPersonPointRecipient::Player => None,
            GreatPersonPointRecipient::PlayerPerOperatingBuildingFamily(key) => Some(key),
        }
    }
}

fn operating_building_counts(game: &Game, actor: PlayerId) -> BTreeMap<&str, usize> {
    let mut counts = BTreeMap::new();
    for building in game
        .players
        .get(actor)
        .into_iter()
        .flat_map(|player| &player.cities)
        .filter_map(|city| game.cities.get(*city))
        .flat_map(|city| &city.districts)
        .filter_map(|district| game.districts.get(*district))
        .flat_map(District::operating_buildings)
    {
        *counts.entry(building.as_str()).or_default() += 1;
    }
    counts
}

/// Add empire policy terms after local modifiers and collect the empire multiplier.
pub(crate) fn apply_great_person_point_policies(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    points: &mut BTreeMap<Class, i32>,
    percent: &mut i32,
) {
    let mut building_counts = None;
    for effect in active_policy_effects(rules, game, actor) {
        let (class, amount, family) = match effect {
            PolicyEffect::GreatPersonPointModifier(modifier) => {
                let Some((class, amount)) = modifier.operation.great_person_points() else {
                    continue;
                };
                (class, amount, modifier.building_family())
            }
            PolicyEffect::GreatPeople {
                class,
                flat,
                building,
            } => (*class, *flat, building.as_deref()),
            PolicyEffect::GreatPeoplePercent(amount) => {
                *percent += amount;
                continue;
            }
            _ => continue,
        };
        let count = family.map_or(1, |key| {
            building_counts
                .get_or_insert_with(|| operating_building_counts(game, actor))
                .iter()
                .filter_map(|(&actual, &count)| {
                    is_kind(rules, ContentKind::Building, actual, key).then_some(count)
                })
                .sum()
        });
        *points.entry(class).or_default() += amount * count as i32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modifier::Value;

    #[test]
    fn policy_great_person_point_modifiers_require_additive_points_and_known_buildings() {
        let mut rules = Ruleset::default();
        rules
            .buildings
            .insert("university".into(), Default::default());
        let points = Value::GreatPersonPoints {
            class: Class::Scientist,
            amount: 200,
        };
        let mut modifier = GreatPersonPointModifier {
            recipient: GreatPersonPointRecipient::PlayerPerOperatingBuildingFamily(
                "university".into(),
            ),
            operation: Operation::Add(points),
        };
        assert!(modifier.is_valid(&rules));
        modifier.operation = Operation::AddPercent(points);
        assert!(!modifier.is_valid(&rules));
        modifier.operation = Operation::Add(points);
        rules.buildings.clear();
        assert!(!modifier.is_valid(&rules));
    }
}
