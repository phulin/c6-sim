use super::{
    CityModifierFacts, DistrictAdjacencyYieldCopy, LiveSuzerainties, Operation, Value, Values,
    YieldChannel,
    recipient::{
        self, CityCondition, DistrictAdjacencyAdjustment, DistrictCondition, DistrictModifier,
        PlayerCondition,
    },
};
use crate::{
    ids::{CityId, PlayerId, PlotId},
    model::{DistrictKind, Feature, Game, Plot, Terrain},
    ordinary_content::ActivePolicySources,
    rules::{DistrictFamily, Ruleset},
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

/// Adjacency adjustments from the sources in one immutable city yield read.
pub(crate) struct DistrictAdjacencyModifiers<'a> {
    all: Vec<&'a DistrictAdjacencyAdjustment>,
    by_family: [Vec<&'a DistrictAdjacencyAdjustment>; DistrictFamily::COUNT],
    copies: Vec<(DistrictFamily, DistrictAdjacencyYieldCopy)>,
}

impl Default for DistrictAdjacencyModifiers<'_> {
    fn default() -> Self {
        Self {
            all: Vec::new(),
            by_family: [const { Vec::new() }; DistrictFamily::COUNT],
            copies: Vec::new(),
        }
    }
}

impl<'a> DistrictAdjacencyModifiers<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        owner: PlayerId,
        city: Option<CityId>,
        policies: Option<&ActivePolicySources<'a>>,
    ) -> Self {
        let mut result = Self::default();
        let Some(player) = game.players.get(owner) else {
            return result;
        };
        result.extend(&player.district_adjacency_modifiers);
        if let Some(definition) = player
            .major_civilization()
            .and_then(|kind| rules.civilizations.get(kind))
        {
            result.extend(&definition.district_adjacency_modifiers);
        }
        if let Some(definition) = player.leader.and_then(|kind| rules.leaders.get(kind)) {
            result.extend(&definition.district_adjacency_modifiers);
        }
        if let Some(definition) = player
            .active_government()
            .and_then(|kind| rules.governments.get(kind))
        {
            result.extend(&definition.district_adjacency_modifiers);
        }
        for (_, definition) in ActivePolicySources::definitions(rules, game, owner, policies) {
            for modifier in &definition.modifiers {
                match modifier {
                    recipient::Modifier::District(DistrictModifier::AdjacencyPercent(
                        adjustment,
                    )) => {
                        result.extend([adjustment]);
                    }
                    recipient::Modifier::District(DistrictModifier::CopyAdjacencyYield {
                        family,
                        copy,
                    }) => {
                        result.copies.push((*family, *copy));
                    }
                    _ => {}
                }
            }
        }
        if let Some((id, city)) = city
            .and_then(|id| game.cities.get(id).map(|city| (id, city)))
            .filter(|(_, city)| city.owner == owner)
        {
            result.extend(&city.district_adjacency_modifiers);
            for (_, _, _, building) in
                crate::ordinary_content::intact_building_definitions(rules, game, id)
            {
                result.extend(&building.district_adjacency_modifiers);
            }
            for (kind, source) in game.world.operational_wonders() {
                if *source == id
                    && let Some(wonder) = rules.wonders.get(*kind)
                {
                    result.extend(&wonder.district_adjacency_modifiers);
                }
            }
        }
        if let Some(religion) = player.religion.and_then(|id| game.world.religions.get(id)) {
            for belief in religion
                .beliefs
                .iter()
                .filter_map(|key| rules.beliefs.get(key))
            {
                result.extend(&belief.district_adjacency_modifiers);
            }
        }
        result
    }

    fn extend(&mut self, adjustments: impl IntoIterator<Item = &'a DistrictAdjacencyAdjustment>) {
        for adjustment in adjustments {
            let family = adjustment
                .conditions
                .iter()
                .find_map(|condition| match condition {
                    DistrictCondition::Family(family) => Some(*family),
                    _ => None,
                });
            match family {
                Some(family) => &mut self.by_family[family.index()],
                None => &mut self.all,
            }
            .push(adjustment);
        }
    }

    pub(crate) fn copies_into(&self, family: DistrictFamily, target: YieldChannel) -> bool {
        self.copies
            .iter()
            .any(|&(candidate, copy)| candidate == family && copy.target == target)
    }

    pub(crate) fn copied_yields(&self, family: DistrictFamily, adjacency: Yields) -> Yields {
        let mut copies = Values::default();
        for &(_, copy) in self
            .copies
            .iter()
            .filter(|&&(candidate, _)| candidate == family)
        {
            copies.add(copy.value(adjacency));
        }
        copies.yields
    }

    pub(crate) fn percent(&self, facts: &DistrictModifierFacts<'_>) -> i32 {
        self.all
            .iter()
            .chain(&self.by_family[facts.family.index()])
            .filter_map(|adjustment| {
                adjustment
                    .conditions
                    .iter()
                    .all(|condition| facts.matches(*condition))
                    .then_some(i64::from(adjustment.value))
            })
            .sum::<i64>()
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }
}

pub(crate) struct DistrictModifierFacts<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    city: Option<CityId>,
    plot: PlotId,
    terrain: Terrain,
    family: DistrictFamily,
    kind: DistrictKind,
    at_war: OnceCell<bool>,
    appeal: OnceCell<i16>,
    suzerainties: LiveSuzerainties<'a>,
    city_facts: OnceCell<Option<CityModifierFacts<'a>>>,
}

impl<'a> DistrictModifierFacts<'a> {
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
            kind,
            at_war: OnceCell::new(),
            appeal: OnceCell::new(),
            suzerainties: LiveSuzerainties::new(game, owner),
            city_facts: OnceCell::new(),
        }
    }

    pub(crate) fn matches(&self, condition: DistrictCondition) -> bool {
        match condition {
            DistrictCondition::Family(family) => self.family == family,
            DistrictCondition::Kind(kind) => self.kind == kind,
            DistrictCondition::Specialty => self
                .rules
                .districts
                .get(self.kind)
                .is_some_and(|def| def.specialty),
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
            PlayerCondition::AtWar => *self.at_war.get_or_init(|| {
                self.game
                    .players
                    .ids()
                    .any(|id| crate::query::at_war(self.game, self.owner, id))
            }),
            PlayerCondition::SuzeraintiesAtLeast { category, minimum } => {
                self.suzerainties.count(category) >= minimum
            }
            _ => condition.matches(self.game, self.owner),
        }
    }

    fn city_matches(&self, condition: CityCondition) -> bool {
        self.city_facts
            .get_or_init(|| {
                self.city
                    .map(|city| CityModifierFacts::new(self.rules, self.game, city, self.owner))
            })
            .as_ref()
            .is_some_and(|facts| facts.matches_condition(condition, None))
    }
}

pub(crate) fn valid_adjacency_adjustment(
    rules: &Ruleset,
    adjustment: &DistrictAdjacencyAdjustment,
) -> bool {
    adjustment
        .conditions
        .iter()
        .all(|condition| valid_district_condition(rules, *condition))
}

pub(crate) fn valid_district_condition(rules: &Ruleset, condition: DistrictCondition) -> bool {
    match condition {
        DistrictCondition::Family(family) => rules
            .districts
            .keys()
            .any(|kind| rules.district_family(kind) == family),
        DistrictCondition::Kind(kind) => rules.districts.contains_key(kind),
        DistrictCondition::City(condition) => condition.is_valid(rules, false),
        _ => true,
    }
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
