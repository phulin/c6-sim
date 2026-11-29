//! Public-documentation-based identity and bounded abilities, not exact game parity.
//! Registered identities explicitly list abilities this simulation does not implement.
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::model::ResourceKind;
use crate::{
    model::{BuildingKind, Feature, Player, Plot, Production, Terrain, UnitKind},
    modifier::Modifier,
    rules::{CivilizationKind, LeaderKind, Ruleset},
    yields::Yields,
};
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;

pub mod actions;
pub mod catalog;
pub mod complete;
pub(crate) mod conquest;
pub mod court_love;
pub mod enkidu;
pub(crate) mod infrastructure;
pub mod traits;
mod unique_content;
pub use unique_content::{
    ContentKind, UniqueBuilding, UniqueContent, UniqueContentCatalog, UniqueImprovement,
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CivilizationDef {
    pub name: String,
    #[serde(with = "crate::rules::compiled_civilizations::optional_leader_key")]
    pub default_leader: Option<LeaderKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_bias: Option<StartBias>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub start_biases: Vec<TieredStartBias>,
    pub abilities: Vec<Ability>,
    pub modifiers: Vec<Modifier>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub district_adjacency_modifiers: Vec<crate::modifier::recipient::DistrictAdjacencyAdjustment>,
    pub unsupported: Vec<String>,
}
/// A geographic preference for a civilization's land start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartBias {
    /// Prefer a land site next to navigable Coast terrain.
    Coast,
    River,
    Terrain {
        terrain: Terrain,
        hills: Option<bool>,
    },
    Feature(Feature),
    Resource(ResourceKind),
}

/// Numbered from the strongest bias to the weakest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartBiasTier {
    One,
    Two,
    Three,
    Four,
    Five,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TieredStartBias {
    pub tier: StartBiasTier,
    pub target: StartBias,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LeaderDef {
    pub name: String,
    pub civilizations: Vec<CivilizationKind>,
    pub abilities: Vec<Ability>,
    pub modifiers: Vec<Modifier>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub district_adjacency_modifiers: Vec<crate::modifier::recipient::DistrictAdjacencyAdjustment>,
    pub unsupported: Vec<String>,
}
/// A district only its civilization or leader may build, in place of `replaces`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UniqueDistrict {
    pub constructible: bool,
    pub civilization: Option<CivilizationKind>,
    pub leader: Option<LeaderKind>,
    pub replaces: Option<DistrictKind>,
}
/// Only variants with executable consumers belong here. Unsupported rules stay in
/// the definition's `unsupported` list, rather than pretending to be implemented.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Ability {
    /// Contextual public-rules mechanics, evaluated by `traits` with authoritative state.
    Rule(traits::Trait),
    TerrainYields {
        terrain: Terrain,
        yields: Yields,
    },
    FeatureYields {
        feature: Feature,
        yields: Yields,
    },
    FoundingBuilding {
        building: crate::model::BuildingKind,
        capital_only: bool,
    },
    FoundingExtraTiles(u32),
    UnitCharges {
        unit: UnitKind,
        extra: u32,
    },
    ResearchBoostPercent {
        technology: i32,
        civic: i32,
    },
    /// Yield per 100 points of defeated unit base combat strength.
    KillYields {
        per_strength: Yields,
    },
    TradeYields {
        international: bool,
        yields: Yields,
    },
    DistrictProduction {
        district: Option<DistrictKind>,
        percent: i32,
    },
    UnitClassProduction {
        class: crate::rules::UnitClass,
        percent: i32,
    },
    ImprovementYields {
        improvement: ImprovementKind,
        yields: Yields,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CivilizationSelection {
    pub civilization: CivilizationKind,
    pub leader: LeaderKind,
}

pub(crate) fn ability_sources<'a>(rules: &'a Ruleset, player: &Player) -> [&'a [Ability]; 2] {
    [
        player
            .major_civilization()
            .and_then(|kind| rules.civilizations.get(kind))
            .map_or(&[], |civilization| civilization.abilities.as_slice()),
        player
            .leader
            .and_then(|kind| rules.leaders.get(kind))
            .map_or(&[], |leader| leader.abilities.as_slice()),
    ]
}
pub fn abilities<'a>(rules: &'a Ruleset, player: &Player) -> impl Iterator<Item = &'a Ability> {
    ability_sources(rules, player).into_iter().flatten()
}
pub fn modifiers<'a>(rules: &'a Ruleset, player: &Player) -> impl Iterator<Item = &'a Modifier> {
    player
        .major_civilization()
        .and_then(|kind| rules.civilizations.get(kind))
        .into_iter()
        .flat_map(|c| c.modifiers.iter())
        .chain(
            player
                .leader
                .and_then(|kind| rules.leaders.get(kind))
                .into_iter()
                .flat_map(|l| l.modifiers.iter()),
        )
}
pub(crate) fn owns(player: &Player, unique: &UniqueContent) -> bool {
    owned_by(player, unique.civilization, unique.leader)
}
pub(crate) fn owns_building(player: &Player, unique: &UniqueBuilding) -> bool {
    owned_by(player, unique.civilization, unique.leader)
}

pub(crate) fn owns_improvement(player: &Player, unique: &UniqueImprovement) -> bool {
    owned_by(player, unique.civilization, unique.leader)
}
pub(crate) fn owns_district(player: &Player, unique: &UniqueDistrict) -> bool {
    owned_by(player, unique.civilization, unique.leader)
}
fn owned_by(
    player: &Player,
    civilization: Option<CivilizationKind>,
    leader: Option<LeaderKind>,
) -> bool {
    civilization.is_none_or(|kind| player.major_civilization() == Some(kind))
        && leader.is_none_or(|kind| player.leader == Some(kind))
}
/// Replacement bases are unavailable to their owner; other players retain them.
pub fn content_available(
    rules: &Ruleset,
    player: &Player,
    kind: ContentKind,
    key: UnitKind,
) -> bool {
    ContentAccess::new(rules, player).available(kind, key)
}

/// Replacement entries shared by queries for one civilization and leader.
pub(crate) struct ReplacementIndex<'a> {
    rules: &'a Ruleset,
    player: &'a Player,
    entries: OnceCell<Vec<(UnitKind, UnitKind)>>,
    districts: OnceCell<Vec<(DistrictKind, DistrictKind)>>,
    buildings: OnceCell<Vec<(BuildingKind, BuildingKind)>>,
}

impl<'a> ReplacementIndex<'a> {
    pub(crate) fn new(rules: &'a Ruleset, player: &'a Player) -> Self {
        Self {
            rules,
            player,
            entries: OnceCell::new(),
            districts: OnceCell::new(),
            buildings: OnceCell::new(),
        }
    }

    fn build(&self) -> Vec<(UnitKind, UnitKind)> {
        self.rules
            .unique_content
            .items
            .iter()
            .filter(|(_, unique)| owns(self.player, unique))
            .filter_map(|(kind, unique)| Some((unique.replaces?, kind)))
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn is_initialized(&self) -> bool {
        self.entries.get().is_some()
    }
}

trait ReplacementLookup {
    fn replacement_for(&self, kind: ContentKind, base: UnitKind) -> UnitKind;
    fn district_for(&self, base: DistrictKind) -> DistrictKind;
    fn building_for(&self, base: BuildingKind) -> BuildingKind;
}

impl ReplacementLookup for ReplacementIndex<'_> {
    fn replacement_for(&self, _kind: ContentKind, base: UnitKind) -> UnitKind {
        // Entries keep catalog key order, so the first matching replacement wins.
        self.entries
            .get_or_init(|| self.build())
            .iter()
            .find(|(replaced, _)| *replaced == base)
            .map_or(base, |&(_, kind)| kind)
    }

    fn building_for(&self, base: BuildingKind) -> BuildingKind {
        self.buildings
            .get_or_init(|| {
                self.rules
                    .unique_content
                    .buildings
                    .iter()
                    .filter(|(_, unique)| owns_building(self.player, unique))
                    .filter_map(|(kind, unique)| Some((unique.replaces?, kind)))
                    .collect()
            })
            .iter()
            .find(|(replaced, _)| *replaced == base)
            .map_or(base, |&(_, kind)| kind)
    }

    fn district_for(&self, base: DistrictKind) -> DistrictKind {
        // Entries keep district order, so the first matching replacement wins.
        self.districts
            .get_or_init(|| {
                self.rules
                    .unique_districts
                    .iter()
                    .filter(|(_, unique)| owns_district(self.player, unique))
                    .filter_map(|(kind, unique)| Some((unique.replaces?, kind)))
                    .collect()
            })
            .iter()
            .find(|(replaced, _)| *replaced == base)
            .map_or(base, |&(_, kind)| kind)
    }
}

pub(crate) struct ContentAccess<'a> {
    pub(crate) rules: &'a Ruleset,
    pub(crate) player: &'a Player,
    replacements: Option<&'a dyn ReplacementLookup>,
}

impl<'a> ContentAccess<'a> {
    pub(crate) fn new(rules: &'a Ruleset, player: &'a Player) -> Self {
        Self {
            rules,
            player,
            replacements: None,
        }
    }

    /// Share an index for these rules, civilization, and leader across lookups.
    pub(crate) fn with_replacements(
        rules: &'a Ruleset,
        player: &'a Player,
        replacements: &'a ReplacementIndex<'_>,
    ) -> Self {
        Self {
            rules,
            player,
            replacements: Some(replacements),
        }
    }

    pub(crate) fn available(&self, kind: ContentKind, key: UnitKind) -> bool {
        if self
            .rules
            .unique_content
            .items
            .get(key)
            .is_some_and(|u| u.kind == kind && (!u.constructible || !owns(self.player, u)))
        {
            return false;
        }
        self.replacement_for(kind, key) == key
    }

    pub(crate) fn replacement_for(&self, kind: ContentKind, base: UnitKind) -> UnitKind {
        match self.replacements {
            Some(replacements) => replacements.replacement_for(kind, base),
            None => replacement_for(self.rules, self.player, kind, base),
        }
    }

    pub(crate) fn building_available(&self, kind: BuildingKind) -> bool {
        if infrastructure::building_root(self.rules, kind).is_err() {
            return false;
        }
        if self
            .rules
            .unique_content
            .buildings
            .get(kind)
            .is_some_and(|u| !u.constructible || !owns_building(self.player, u))
        {
            return false;
        }
        let owned = match self.replacements {
            Some(replacements) => replacements.building_for(kind),
            None => building_for(self.rules, self.player, kind),
        };
        owned == kind
    }

    pub(crate) fn district_available(&self, kind: DistrictKind) -> bool {
        if infrastructure::district_root(self.rules, kind).is_err() {
            return false;
        }
        if self
            .rules
            .unique_districts
            .get(kind)
            .is_some_and(|u| !u.constructible || !owns_district(self.player, u))
        {
            return false;
        }
        self.district_for(kind) == kind
    }

    pub(crate) fn district_for(&self, base: DistrictKind) -> DistrictKind {
        match self.replacements {
            Some(replacements) => replacements.district_for(base),
            None => district_for(self.rules, self.player, base),
        }
    }
}

pub fn replacement_for(
    rules: &Ruleset,
    player: &Player,
    kind: ContentKind,
    base: UnitKind,
) -> UnitKind {
    rules
        .unique_content
        .items
        .iter()
        .find(|(_, u)| u.kind == kind && u.replaces == Some(base) && owns(player, u))
        .map_or(base, |(kind, _)| kind)
}
/// The building this player constructs in place of the base kind.
pub fn building_for(rules: &Ruleset, player: &Player, base: BuildingKind) -> BuildingKind {
    rules
        .unique_content
        .buildings
        .iter()
        .find(|(_, u)| u.replaces == Some(base) && owns_building(player, u))
        .map_or(base, |(kind, _)| kind)
}

pub fn building_available(rules: &Ruleset, player: &Player, kind: BuildingKind) -> bool {
    ContentAccess::new(rules, player).building_available(kind)
}

pub fn is_building(rules: &Ruleset, actual: BuildingKind, base: BuildingKind) -> bool {
    infrastructure::building_matches(rules, actual, base)
}

/// Whether this player can construct the improvement under its ownership and replacement rules.
pub fn improvement_available(rules: &Ruleset, player: &Player, kind: ImprovementKind) -> bool {
    ImprovementAccess::resolve(rules, player, ImprovementAccess::bit(kind)).allows(kind)
}

/// Owner eligibility for the improvement definitions in one ruleset.
pub(crate) struct ImprovementAccess(u64);

impl ImprovementAccess {
    const ALL: u64 = u64::MAX >> (u64::BITS as usize - ImprovementKind::ALL.len());

    fn bit(kind: ImprovementKind) -> u64 {
        1 << kind.index()
    }

    pub(crate) fn new(rules: &Ruleset, player: &Player) -> Self {
        Self::resolve(rules, player, Self::ALL)
    }

    fn resolve(rules: &Ruleset, player: &Player, requested: u64) -> Self {
        let mut allowed = requested;
        let mut unreplaced = requested;
        for (kind, unique) in rules.unique_content.improvements.iter() {
            let own_kind = Self::bit(kind);
            let replaces = unique.replaces.map_or(0, Self::bit) & unreplaced;
            if (own_kind | replaces) & allowed == 0 {
                continue;
            }
            if owns_improvement(player, unique) {
                // The first owned declaration wins in catalog order, even if
                // its improvement is unconstructible or has no definition.
                unreplaced &= !replaces;
                allowed &= !(replaces & !own_kind);
            } else {
                allowed &= !own_kind;
            }
            if !unique.constructible {
                allowed &= !own_kind;
            }
        }
        Self(allowed)
    }

    fn allows(&self, kind: ImprovementKind) -> bool {
        self.0 & Self::bit(kind) != 0
    }

    pub(crate) fn sources(
        self,
        rules: &Ruleset,
    ) -> impl Iterator<Item = (ImprovementKind, &crate::rules::ImprovementDef)> {
        let mut kinds = self.0;
        std::iter::from_fn(move || {
            if kinds == 0 {
                return None;
            }
            let index = kinds.trailing_zeros() as usize;
            kinds &= kinds - 1;
            Some(ImprovementKind::ALL[index])
        })
        .filter_map(|kind| Some((kind, rules.improvements.get(kind)?)))
    }
}

/// The district this player builds in place of `base`.
pub fn district_for(rules: &Ruleset, player: &Player, base: DistrictKind) -> DistrictKind {
    rules
        .unique_districts
        .iter()
        .find(|(_, u)| u.replaces == Some(base) && owns_district(player, u))
        .map_or(base, |(kind, _)| kind)
}
/// Replacement bases are unavailable to their owner; other players retain them.
pub fn district_available(rules: &Ruleset, player: &Player, kind: DistrictKind) -> bool {
    ContentAccess::new(rules, player).district_available(kind)
}
/// Check whether the actual district satisfies a requirement naming `base`.
pub fn is_district(rules: &Ruleset, actual: DistrictKind, base: DistrictKind) -> bool {
    infrastructure::district_matches(rules, actual, base)
}
/// Check whether the actual content satisfies a requirement naming this definition.
pub fn is_kind(rules: &Ruleset, kind: ContentKind, actual: UnitKind, base: UnitKind) -> bool {
    actual == base
        || rules
            .unique_content
            .items
            .get(actual)
            .is_some_and(|u| u.kind == kind && u.replaces == Some(base))
}
pub fn plot_yields(rules: &Ruleset, player: &Player, plot: &Plot) -> Yields {
    plot_yields_from_abilities(abilities(rules, player), plot)
}

pub(crate) fn plot_yields_from_abilities<'a>(
    abilities: impl Iterator<Item = &'a Ability>,
    plot: &Plot,
) -> Yields {
    abilities.fold(Yields::ZERO, |sum, a| {
        sum + match a {
            Ability::TerrainYields { terrain, yields } if *terrain == plot.terrain => *yields,
            Ability::FeatureYields { feature, yields } if Some(*feature) == plot.feature => *yields,
            Ability::ImprovementYields {
                improvement,
                yields,
            } if plot
                .improvement
                .as_ref()
                .is_some_and(|i| !i.pillaged && &i.kind == improvement) =>
            {
                *yields
            }
            _ => Yields::ZERO,
        }
    })
}
pub fn unit_charge_bonus(rules: &Ruleset, player: &Player, kind: UnitKind) -> u32 {
    let special = match kind {
        UnitKind::Inquisitor if traits::has(rules, player, traits::Trait::ElEscorial) => 1,
        UnitKind::MilitaryEngineer if traits::has(rules, player, traits::Trait::WorkshopWorld) => 2,
        _ => 0,
    };
    abilities(rules, player)
        .filter_map(|a| match a {
            Ability::UnitCharges { unit, extra } if *unit == kind => Some(*extra),
            _ => None,
        })
        .fold(special, u32::saturating_add)
}
pub fn founding_buildings(rules: &Ruleset, player: &Player, capital: bool) -> Vec<BuildingKind> {
    abilities(rules, player)
        .filter_map(|a| match a {
            Ability::FoundingBuilding {
                building,
                capital_only,
            } if !capital_only || capital => Some(*building),
            _ => None,
        })
        .collect()
}
pub fn founding_extra_tiles(rules: &Ruleset, player: &Player) -> u32 {
    abilities(rules, player)
        .filter_map(|a| match a {
            Ability::FoundingExtraTiles(n) => Some(*n),
            _ => None,
        })
        .fold(0, u32::saturating_add)
}
pub fn research_boost_percent(rules: &Ruleset, player: &Player, civic: bool) -> i32 {
    if !civic && traits::has(rules, player, traits::Trait::EnumaAnuEnlil) {
        return 100;
    }
    abilities(rules, player)
        .filter_map(|a| match a {
            Ability::ResearchBoostPercent {
                technology,
                civic: c,
            } => Some(if civic { *c } else { *technology }),
            _ => None,
        })
        .max()
        .unwrap_or(40)
        .clamp(0, 100)
}
pub fn kill_yields(rules: &Ruleset, player: &Player, defeated_strength: i32) -> Yields {
    abilities(rules, player).fold(Yields::ZERO, |sum, a| {
        sum + match a {
            Ability::KillYields { per_strength } => {
                per_strength.scale_percent(defeated_strength.max(0))
            }
            _ => Yields::ZERO,
        }
    })
}
pub fn trade_yields(rules: &Ruleset, player: &Player, international: bool) -> Yields {
    abilities(rules, player).fold(Yields::ZERO, |sum, a| {
        sum + match a {
            Ability::TradeYields {
                international: i,
                yields,
            } if *i == international => *yields,
            _ => Yields::ZERO,
        }
    })
}
pub fn production_percent(rules: &Ruleset, player: &Player, production: &Production) -> i32 {
    abilities(rules, player)
        .filter_map(|a| match (a, production) {
            (
                Ability::DistrictProduction { district, percent },
                Production::District { kind, .. },
            ) if district.is_none_or(|d| is_district(rules, *kind, d)) => Some(*percent),
            _ => None,
        })
        .fold(0, i32::saturating_add)
}
pub fn validate_selection(
    rules: &Ruleset,
    selection: &CivilizationSelection,
) -> Result<(), String> {
    validate_selection_keys(rules, selection.civilization, selection.leader)
}

pub(crate) fn validate_selection_keys(
    rules: &Ruleset,
    civilization: CivilizationKind,
    leader: LeaderKind,
) -> Result<(), String> {
    if !rules.civilizations.contains_key(civilization) {
        return Err(format!("unknown civilization: {civilization}"));
    }
    let definition = rules
        .leaders
        .get(leader)
        .ok_or_else(|| format!("unknown leader: {leader}"))?;
    if !definition.civilizations.contains(&civilization) {
        return Err(format!("leader {leader} cannot lead {civilization}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexed_replacements_keep_kind_ownership_key_order_and_fallback() {
        let mut rules = Ruleset::default();
        let player = Player {
            civilization: Some(crate::model::PlayerCivilization::Major(
                CivilizationKind::Germany,
            )),
            leader: Some(LeaderKind::LudwigIi),
            ..Player::default()
        };
        let unit = UniqueContent {
            constructible: true,
            kind: ContentKind::Unit,
            civilization: player.major_civilization(),
            leader: player.leader,
            replaces: Some(UnitKind::Warrior),
        };
        rules.unique_content.items = [
            (UnitKind::Slinger, unit.clone()),
            (
                UnitKind::Archer,
                UniqueContent {
                    leader: Some(LeaderKind::FrederickBarbarossa),
                    ..unit.clone()
                },
            ),
            (
                UnitKind::BarbarianHorseman,
                UniqueContent {
                    constructible: false,
                    ..unit
                },
            ),
        ]
        .into_iter()
        .collect();
        rules.unique_districts.insert(
            DistrictKind::Hansa,
            UniqueDistrict {
                constructible: true,
                civilization: player.major_civilization(),
                leader: player.leader,
                replaces: Some(DistrictKind::IndustrialZone),
            },
        );
        let replacements = ReplacementIndex::new(&rules, &player);
        let content = ContentAccess::with_replacements(&rules, &player, &replacements);
        assert_eq!(
            content.replacement_for(ContentKind::Unit, UnitKind::Warrior),
            UnitKind::BarbarianHorseman
        );
        assert_eq!(
            content.district_for(DistrictKind::IndustrialZone),
            DistrictKind::Hansa
        );
        assert_eq!(
            content.replacement_for(ContentKind::Unit, UnitKind::Scout),
            UnitKind::Scout
        );
        assert!(!content.available(ContentKind::Unit, UnitKind::Warrior));
        assert!(!content.available(ContentKind::Unit, UnitKind::BarbarianHorseman));
        assert!(content.available(ContentKind::Unit, UnitKind::Slinger));

        rules
            .unique_content
            .items
            .remove(UnitKind::BarbarianHorseman);
        let replacements = ReplacementIndex::new(&rules, &player);
        let content = ContentAccess::with_replacements(&rules, &player, &replacements);
        assert_eq!(
            content.replacement_for(ContentKind::Unit, UnitKind::Warrior),
            UnitKind::Slinger
        );
    }
}
