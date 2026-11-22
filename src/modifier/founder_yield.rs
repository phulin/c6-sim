//! Recurring national yields from the actor's effective religion.
use super::{Adjustments, Operation, Value};
use crate::{
    civilization::{ContentKind, is_kind},
    ids::PlayerId,
    model::{Game, Key},
    production::district_operational,
    religion::{effective_religion, majority},
    rules::Ruleset,
    yields::Yields,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
    sync::LazyLock,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FounderYieldScope {
    /// Sum followers worldwide before dividing into complete groups.
    Followers {
        group_size: NonZeroU32,
    },
    MajorityCities,
    MajorityCitiesWithWonder,
    /// Count each operating instance of this district or one of its replacements.
    MajorityCityDistricts(Key),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FounderYieldModifier {
    pub scope: FounderYieldScope,
    /// Additive national yields in hundredths per matching group, city, or district.
    pub operations: Vec<Operation>,
}

impl FounderYieldModifier {
    pub(crate) fn is_valid(&self, rules: &Ruleset) -> bool {
        if let FounderYieldScope::MajorityCityDistricts(key) = &self.scope
            && !rules.districts.contains_key(key)
        {
            return false;
        }
        !self.operations.is_empty()
            && self.operations.iter().all(|operation| {
                matches!(
                    operation,
                    Operation::Add(
                        Value::Gold(_) | Value::Science(_) | Value::Culture(_) | Value::Faith(_)
                    )
                )
            })
    }

    fn yields(&self, count: i64) -> Yields {
        let rate = Adjustments::from_operations(&self.operations).add.yields;
        let total = |amount| {
            i64::from(amount)
                .saturating_mul(count)
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
        };
        Yields {
            gold: total(rate.gold),
            science: total(rate.science),
            culture: total(rate.culture),
            faith: total(rate.faith),
            ..Yields::ZERO
        }
    }
}

pub(crate) fn stock_modifiers(key: &str) -> &'static [FounderYieldModifier] {
    use FounderYieldScope::*;
    use Value::{Culture, Faith, Gold, Science};
    static RULES: LazyLock<BTreeMap<&str, Vec<FounderYieldModifier>>> = LazyLock::new(|| {
        let effect = |scope, values: &[Value]| FounderYieldModifier {
            scope,
            operations: values.iter().copied().map(Operation::Add).collect(),
        };
        let four_followers = || Followers {
            group_size: NonZeroU32::new(4).unwrap(),
        };
        BTreeMap::from([
            ("tithe", vec![effect(MajorityCities, &[Gold(300)])]),
            (
                "cross_cultural_dialogue",
                vec![effect(four_followers(), &[Science(100)])],
            ),
            (
                "world_church",
                vec![effect(four_followers(), &[Culture(100)])],
            ),
            ("pilgrimage", vec![effect(MajorityCities, &[Faith(200)])]),
            (
                "stewardship",
                vec![
                    effect(MajorityCityDistricts("campus".into()), &[Science(100)]),
                    effect(MajorityCityDistricts("commercial_hub".into()), &[Gold(100)]),
                ],
            ),
            (
                "lay_ministry",
                vec![
                    effect(
                        MajorityCityDistricts("theater_square".into()),
                        &[Culture(100)],
                    ),
                    effect(MajorityCityDistricts("holy_site".into()), &[Faith(100)]),
                ],
            ),
            (
                "sacred_places",
                vec![effect(
                    MajorityCitiesWithWonder,
                    &[Gold(200), Science(200), Culture(200), Faith(200)],
                )],
            ),
        ])
    });
    RULES.get(key).map_or(&[], Vec::as_slice)
}

pub(crate) fn recurring_yields(rules: &Ruleset, game: &Game, actor: PlayerId) -> Yields {
    use FounderYieldScope::*;
    let Some(religion) = effective_religion(game, actor) else {
        return Yields::ZERO;
    };
    let Some(active) = game.world.religions.get(religion) else {
        return Yields::ZERO;
    };
    let effects: Vec<_> = active
        .beliefs
        .iter()
        .flat_map(|key| {
            // Older definitions omit this channel, regardless of their other effects.
            rules
                .beliefs
                .get(key)
                .map(|def| def.founder_yield_modifiers.as_slice())
                .filter(|effects| !effects.is_empty())
                .unwrap_or_else(|| stock_modifiers(key))
        })
        .collect();
    if effects.is_empty() {
        return Yields::ZERO;
    }

    let mut count_followers = false;
    let mut count_cities = false;
    let mut count_wonder_cities = false;
    let mut districts = BTreeMap::new();
    for effect in &effects {
        match &effect.scope {
            Followers { .. } => count_followers = true,
            MajorityCities => count_cities = true,
            MajorityCitiesWithWonder => count_wonder_cities = true,
            MajorityCityDistricts(family) => {
                districts.insert(family.as_str(), 0);
            }
        }
    }
    let need_majority = count_cities || count_wonder_cities || !districts.is_empty();
    let wonders: BTreeSet<_> = if count_wonder_cities {
        game.world.wonders.values().copied().collect()
    } else {
        BTreeSet::new()
    };
    let mut followers = 0i64;
    let mut cities = 0;
    let mut wonder_cities = 0;
    for (id, city) in game.cities.iter() {
        if count_followers {
            let count = city.religion_followers.get(&religion).copied().unwrap_or(0);
            followers = followers.saturating_add(i64::from(count));
        }
        if !need_majority || majority(city) != Some(religion) {
            continue;
        }
        if count_cities {
            cities += 1;
        }
        if count_wonder_cities && wonders.contains(&id) {
            wonder_cities += 1;
        }
        if !districts.is_empty() {
            for district in city
                .districts
                .iter()
                .filter_map(|&id| game.districts.get(id))
                .filter(|district| district_operational(district))
            {
                for (&family, count) in &mut districts {
                    if is_kind(rules, ContentKind::District, &district.kind, family) {
                        *count += 1;
                    }
                }
            }
        }
    }
    effects.into_iter().fold(Yields::ZERO, |total, effect| {
        let count = match &effect.scope {
            Followers { group_size } => followers / i64::from(group_size.get()),
            MajorityCities => cities,
            MajorityCitiesWithWonder => wonder_cities,
            MajorityCityDistricts(family) => districts[family.as_str()],
        };
        total + effect.yields(count)
    })
}
