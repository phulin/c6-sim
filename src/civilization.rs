//! Public-documentation-based identity and bounded abilities, not exact game parity.
//! Registered identities explicitly list abilities this simulation does not implement.
use crate::{
    model::{Feature, Key, Player, Plot, Production, Terrain},
    modifier::Modifier,
    rules::Ruleset,
    yields::Yields,
};
use serde::{Deserialize, Serialize};

pub mod actions;
pub mod catalog;
pub mod complete;
pub(crate) mod conquest;
pub mod court_love;
pub mod enkidu;
pub(crate) mod infrastructure;
pub mod traits;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CivilizationDef {
    pub name: String,
    pub default_leader: Key,
    pub abilities: Vec<Ability>,
    pub modifiers: Vec<Modifier>,
    pub unsupported: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LeaderDef {
    pub name: String,
    pub civilizations: Vec<Key>,
    pub abilities: Vec<Ability>,
    pub modifiers: Vec<Modifier>,
    pub unsupported: Vec<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContentKind {
    Unit,
    Building,
    District,
    Improvement,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UniqueContent {
    /// False for generated-only units or improvements requiring an unimplemented creation method.
    pub constructible: bool,
    pub kind: ContentKind,
    pub civilization: Option<Key>,
    pub leader: Option<Key>,
    pub replaces: Option<Key>,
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
        building: Key,
        capital_only: bool,
    },
    FoundingExtraTiles(u32),
    UnitCharges {
        unit: Key,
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
        district: Option<Key>,
        percent: i32,
    },
    UnitClassProduction {
        class: crate::rules::UnitClass,
        percent: i32,
    },
    ImprovementYields {
        improvement: Key,
        yields: Yields,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CivilizationSelection {
    pub civilization: Key,
    pub leader: Key,
}

pub fn abilities<'a>(rules: &'a Ruleset, player: &Player) -> impl Iterator<Item = &'a Ability> {
    rules
        .civilizations
        .get(&player.civilization)
        .into_iter()
        .flat_map(|c| c.abilities.iter())
        .chain(
            rules
                .leaders
                .get(&player.leader)
                .into_iter()
                .flat_map(|l| l.abilities.iter()),
        )
}
pub fn modifiers<'a>(rules: &'a Ruleset, player: &Player) -> impl Iterator<Item = &'a Modifier> {
    rules
        .civilizations
        .get(&player.civilization)
        .into_iter()
        .flat_map(|c| c.modifiers.iter())
        .chain(
            rules
                .leaders
                .get(&player.leader)
                .into_iter()
                .flat_map(|l| l.modifiers.iter()),
        )
}
fn owns(player: &Player, unique: &UniqueContent) -> bool {
    unique
        .civilization
        .as_ref()
        .is_none_or(|c| c == &player.civilization)
        && unique.leader.as_ref().is_none_or(|l| l == &player.leader)
}
/// Replacement bases are unavailable to their owner; other players retain them.
pub fn content_available(rules: &Ruleset, player: &Player, kind: ContentKind, key: &str) -> bool {
    if matches!(kind, ContentKind::District | ContentKind::Building)
        && infrastructure::root(rules, kind, key).is_err()
    {
        return false;
    }
    if rules
        .unique_content
        .get(key)
        .is_some_and(|u| u.kind == kind && (!u.constructible || !owns(player, u)))
    {
        return false;
    }
    replacement_for(rules, player, kind, key) == key
}
pub fn replacement_for<'a>(
    rules: &'a Ruleset,
    player: &Player,
    kind: ContentKind,
    base: &'a str,
) -> &'a str {
    rules
        .unique_content
        .iter()
        .find(|(_, u)| u.kind == kind && u.replaces.as_deref() == Some(base) && owns(player, u))
        .map_or(base, |(k, _)| k.as_str())
}
/// Check whether the actual content satisfies a requirement naming this definition.
pub fn is_kind(rules: &Ruleset, kind: ContentKind, actual: &str, base: &str) -> bool {
    if matches!(kind, ContentKind::District | ContentKind::Building) {
        return infrastructure::matches_ancestor(rules, kind, actual, base);
    }
    actual == base
        || rules
            .unique_content
            .get(actual)
            .is_some_and(|u| u.kind == kind && u.replaces.as_deref() == Some(base))
}
pub fn plot_yields(rules: &Ruleset, player: &Player, plot: &Plot) -> Yields {
    abilities(rules, player).fold(Yields::ZERO, |sum, a| {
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
pub fn unit_charge_bonus(rules: &Ruleset, player: &Player, kind: &str) -> u32 {
    let special = match kind {
        "inquisitor" if traits::has(rules, player, traits::Trait::ElEscorial) => 1,
        "military_engineer" if traits::has(rules, player, traits::Trait::WorkshopWorld) => 2,
        _ => 0,
    };
    abilities(rules, player)
        .filter_map(|a| match a {
            Ability::UnitCharges { unit, extra } if unit == kind => Some(*extra),
            _ => None,
        })
        .fold(special, u32::saturating_add)
}
pub fn founding_buildings(rules: &Ruleset, player: &Player, capital: bool) -> Vec<Key> {
    abilities(rules, player)
        .filter_map(|a| match a {
            Ability::FoundingBuilding {
                building,
                capital_only,
            } if !capital_only || capital => Some(building.clone()),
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
            ) if district
                .as_ref()
                .is_none_or(|d| is_kind(rules, ContentKind::District, kind, d)) =>
            {
                Some(*percent)
            }
            _ => None,
        })
        .fold(0, i32::saturating_add)
}
pub fn validate_selection(
    rules: &Ruleset,
    selection: &CivilizationSelection,
) -> Result<(), String> {
    if !rules.civilizations.contains_key(&selection.civilization) {
        return Err(format!("unknown civilization: {}", selection.civilization));
    }
    let leader = rules
        .leaders
        .get(&selection.leader)
        .ok_or_else(|| format!("unknown leader: {}", selection.leader))?;
    if !leader.civilizations.contains(&selection.civilization) {
        return Err(format!(
            "leader {} cannot lead {}",
            selection.leader, selection.civilization
        ));
    }
    Ok(())
}
