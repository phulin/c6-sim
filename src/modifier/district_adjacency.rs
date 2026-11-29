use super::{
    Condition, Context, Effect, LiveSuzerainties, Modifier, Operation, Recipient,
    RecipientCondition, RecipientFacts, Value, Values,
    recipient::{self, CityCondition, DistrictCondition, DistrictModifier, PlayerCondition},
};
use crate::{
    ids::{CityId, PlayerId, PlotId},
    model::{DistrictKind, Feature, Game, Plot, Terrain},
    ordinary_content::ActivePolicySources,
    rules::{DistrictFamily, PolicyModifierDef, Ruleset},
    yields::Yields,
};
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistrictAdjacencyRecipient {
    /// Applies to the owner's districts with this effective family key.
    OwnedDistrictFamily(DistrictKind),
}

/// The terrain or feature recorded on one adjacent plot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AdjacentPlotCondition {
    Terrain(Terrain),
    Feature(Feature),
}

impl AdjacentPlotCondition {
    fn matches(self, plot: &Plot) -> bool {
        match self {
            Self::Terrain(terrain) => plot.terrain == terrain,
            Self::Feature(feature) => plot.feature == Some(feature),
        }
    }
}

/// Adds a yield for each adjacent plot that meets the condition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DistrictAdjacencyYieldModifier {
    pub recipient: DistrictAdjacencyRecipient,
    pub adjacent: AdjacentPlotCondition,
    pub operation: Operation,
}

impl DistrictAdjacencyYieldModifier {
    pub(crate) fn is_valid(&self, rules: &Ruleset) -> bool {
        let DistrictAdjacencyRecipient::OwnedDistrictFamily(family) = &self.recipient;
        self.yield_value().is_some()
            && rules.districts.contains_key(*family)
            && rules
                .unique_districts
                .get(*family)
                .is_none_or(|unique| unique.replaces.is_none())
    }

    pub(crate) fn applies_to(&self, family: DistrictKind) -> bool {
        let DistrictAdjacencyRecipient::OwnedDistrictFamily(target) = &self.recipient;
        *target == family
    }

    fn yield_value(&self) -> Option<Value> {
        match self.operation {
            Operation::Add(value) if value.is_yield() => Some(value),
            _ => None,
        }
    }

    pub(crate) fn contribution<'a>(&self, plots: impl Iterator<Item = &'a Plot>) -> Yields {
        let Some(value) = self.yield_value() else {
            return Yields::ZERO;
        };
        let count = plots.filter(|plot| self.adjacent.matches(plot)).count() as i32;
        let mut amount = Values::default();
        amount.add(value);
        amount.yields.scale_percent(count * 100)
    }
}

/// Percentage rules from the sources in one immutable city yield read.
pub(crate) struct DistrictAdjacencyModifiers<'a> {
    all: Vec<AdjacencyAdjustment<'a>>,
    by_family: [Vec<AdjacencyAdjustment<'a>>; DistrictFamily::COUNT],
}

impl Default for DistrictAdjacencyModifiers<'_> {
    fn default() -> Self {
        Self {
            all: Vec::new(),
            by_family: [const { Vec::new() }; DistrictFamily::COUNT],
        }
    }
}

enum AdjacencyConditions<'a> {
    Legacy(&'a Condition),
    Typed(&'a [DistrictCondition]),
}

struct AdjacencyAdjustment<'a> {
    conditions: AdjacencyConditions<'a>,
    percent: i32,
}

impl<'a> DistrictAdjacencyModifiers<'a> {
    pub(crate) fn from_policies(
        rules: &'a Ruleset,
        game: &'a Game,
        owner: PlayerId,
        policies: Option<&ActivePolicySources<'a>>,
    ) -> Self {
        let mut result = Self::default();
        for (_, definition) in ActivePolicySources::definitions(rules, game, owner, policies) {
            for modifier in &definition.modifiers {
                let PolicyModifierDef::Recipient(recipient::Modifier::District(
                    DistrictModifier::AdjacencyPercent(adjustment),
                )) = modifier
                else {
                    continue;
                };
                let family = adjustment
                    .conditions
                    .iter()
                    .find_map(|condition| match condition {
                        DistrictCondition::Family(family) => Some(*family),
                        _ => None,
                    });
                let bucket = match family {
                    Some(family) => &mut result.by_family[family.index()],
                    None => &mut result.all,
                };
                bucket.push(AdjacencyAdjustment {
                    conditions: AdjacencyConditions::Typed(&adjustment.conditions),
                    percent: adjustment.value,
                });
            }
        }
        result
    }

    pub(crate) fn add_legacy(&mut self, rules: &Ruleset, modifier: &'a Modifier) {
        let Effect::DistrictAdjacencyPercent { district, percent } = modifier.effect else {
            return;
        };
        self.by_family[rules.district_family(district).index()].push(AdjacencyAdjustment {
            conditions: AdjacencyConditions::Legacy(&modifier.condition),
            percent,
        });
    }

    pub(crate) fn percent(&self, facts: &DistrictAdjacencyFacts<'_>) -> i32 {
        self.all
            .iter()
            .chain(&self.by_family[facts.family.index()])
            .filter_map(|adjustment| {
                facts
                    .matches_adjustment(&adjustment.conditions)
                    .then_some(i64::from(adjustment.percent))
            })
            .sum::<i64>()
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }
}

pub(crate) struct DistrictAdjacencyFacts<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    city: Option<CityId>,
    plot: PlotId,
    terrain: Terrain,
    family: DistrictFamily,
    at_war: OnceCell<bool>,
    appeal: OnceCell<i16>,
    suzerainties: LiveSuzerainties<'a>,
    city_facts: OnceCell<Option<RecipientFacts<'a>>>,
    legacy_context: OnceCell<Context<'a>>,
}

impl<'a> DistrictAdjacencyFacts<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        owner: PlayerId,
        city: Option<CityId>,
        plot: PlotId,
        terrain: Terrain,
        kind: DistrictKind,
    ) -> Self {
        Self {
            rules,
            game,
            owner,
            city,
            plot,
            terrain,
            family: rules.district_family(kind),
            at_war: OnceCell::new(),
            appeal: OnceCell::new(),
            suzerainties: LiveSuzerainties::new(game, owner),
            city_facts: OnceCell::new(),
            legacy_context: OnceCell::new(),
        }
    }

    fn matches_adjustment(&self, conditions: &AdjacencyConditions<'_>) -> bool {
        match conditions {
            AdjacencyConditions::Typed(conditions) => {
                conditions.iter().all(|condition| self.matches(*condition))
            }
            AdjacencyConditions::Legacy(Condition::District(kind)) => {
                self.family == self.rules.district_family(*kind)
            }
            AdjacencyConditions::Legacy(condition) => {
                condition.matches(self.legacy_context.get_or_init(|| self.legacy_context()))
            }
        }
    }

    fn legacy_context(&self) -> Context<'a> {
        let mut context = if let Some(city) = self.city.and_then(|city| self.game.cities.get(city))
        {
            crate::query::city_context(self.game, city)
        } else {
            let owner = self.game.players.get(self.owner);
            Context {
                technologies: owner.map(|player| &player.technologies),
                civics: owner.map(|player| &player.civics),
                at_war: self.owner_matches(PlayerCondition::AtWar),
                ..Context::default()
            }
        };
        context.terrain = Some(self.terrain);
        context
    }

    fn matches(&self, condition: DistrictCondition) -> bool {
        match condition {
            DistrictCondition::Family(family) => self.family == family,
            DistrictCondition::City(CityCondition::Owner(condition)) => {
                self.owner_matches(condition)
            }
            DistrictCondition::City(condition) => self.city_matches(condition),
            DistrictCondition::Terrain(terrain) => self.terrain == terrain,
            DistrictCondition::AppealAtLeast(minimum) => {
                *self
                    .appeal
                    .get_or_init(|| crate::geography::appeal(self.rules, self.game, self.plot))
                    >= minimum
            }
        }
    }

    fn owner_matches(&self, condition: PlayerCondition) -> bool {
        match condition {
            PlayerCondition::HasTechnology(key) => self
                .game
                .players
                .get(self.owner)
                .is_some_and(|player| player.technologies.contains(&key)),
            PlayerCondition::HasCivic(key) => self
                .game
                .players
                .get(self.owner)
                .is_some_and(|player| player.civics.contains(&key)),
            PlayerCondition::AtWar => *self.at_war.get_or_init(|| {
                self.game
                    .players
                    .ids()
                    .any(|id| crate::query::at_war(self.game, self.owner, id))
            }),
            PlayerCondition::SuzeraintiesAtLeast { category, minimum } => {
                self.suzerainties.count(category) >= minimum
            }
        }
    }

    fn city_matches(&self, condition: CityCondition) -> bool {
        let condition = match condition {
            CityCondition::City(fact) => RecipientCondition::City(fact),
            CityCondition::OperatingDistrictOnRiver(kind) => {
                RecipientCondition::CityOperatingDistrictOnRiver(kind)
            }
            CityCondition::PlacedSpecialtyDistrictsAtLeast(minimum) => {
                RecipientCondition::CityPlacedSpecialtyDistricts(minimum)
            }
            CityCondition::LoyaltyAtLeast(minimum) => RecipientCondition::LoyaltyAtLeast(minimum),
            // Policy grants have an owner but no individual source city.
            CityCondition::Owner(_)
            | CityCondition::SameCity
            | CityCondition::SourceCityPowered
            | CityCondition::WithinSourceRadius(_) => return false,
        };
        self.city_facts
            .get_or_init(|| {
                RecipientFacts::resolve(self.rules, self.game, Recipient::City(self.city?))
            })
            .as_ref()
            .is_some_and(|facts| facts.matches(self.game, None, self.owner, || None, 0, &condition))
    }
}

pub(crate) fn valid_policy_adjacency_modifier(
    rules: &Ruleset,
    modifier: &recipient::Modifier,
) -> bool {
    let recipient::Modifier::District(DistrictModifier::AdjacencyPercent(adjustment)) = modifier
    else {
        return false;
    };
    adjustment
        .conditions
        .iter()
        .all(|condition| match condition {
            DistrictCondition::Family(family) => rules
                .districts
                .keys()
                .any(|kind| rules.district_family(kind) == *family),
            DistrictCondition::City(CityCondition::OperatingDistrictOnRiver(kind)) => {
                rules.districts.contains_key(*kind)
            }
            DistrictCondition::City(CityCondition::City(fact)) => {
                crate::ordinary_content::city_condition_references_valid(rules, fact)
            }
            DistrictCondition::City(CityCondition::Owner(PlayerCondition::HasTechnology(key))) => {
                rules.technologies.contains_key(&(*key).into())
            }
            DistrictCondition::City(CityCondition::Owner(PlayerCondition::HasCivic(key))) => {
                rules.civics.contains_key(&(*key).into())
            }
            DistrictCondition::City(
                CityCondition::SameCity
                | CityCondition::SourceCityPowered
                | CityCondition::WithinSourceRadius(_),
            ) => false,
            _ => true,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn adjacency_buckets_cover_only_base_district_families() {
        let rules = crate::content::stock_ruleset();
        let mut base_indices = BTreeSet::new();

        for &kind in DistrictKind::ALL {
            let base = rules.district_base(kind);
            let family = kind.stock_family();
            assert_eq!(family, base.stock_family(), "{kind}");
            assert_eq!(family, rules.district_family(kind), "{kind}");
            if kind == base {
                assert!(base_indices.insert(family.index()), "{kind}");
            }
        }

        let buckets = DistrictAdjacencyModifiers::default();
        assert_eq!(
            base_indices.into_iter().collect::<Vec<_>>(),
            (0..buckets.by_family.len()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn adjacency_family_respects_an_installed_replacement_parent() {
        let mut rules = crate::content::stock_ruleset();
        rules
            .unique_districts
            .get_mut(DistrictKind::Lavra)
            .unwrap()
            .replaces = Some(DistrictKind::Campus);

        assert_eq!(DistrictKind::Lavra.stock_family(), DistrictFamily::HolySite);
        assert_eq!(
            rules.district_family(DistrictKind::Lavra),
            DistrictFamily::Campus
        );
    }
}
