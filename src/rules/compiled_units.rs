//! Dense unit identities scoped to one installed ruleset.
use super::{
    Ruleset, UnitDef,
    compiled_construction::{
        CompiledConstruction, ResearchCompletions, ResearchPrerequisites, ResourceRequirement,
    },
    rule_catalog::{RuleCatalog, RuleEntry},
    rule_keys::rule_kind,
};
use crate::{
    civilization::{self, ContentKind, UniqueContent},
    model::Player,
};
use std::{collections::BTreeMap, sync::Arc};

rule_kind!(
    /// A unit's ruleset key. Managed games share the installed unit key table.
    UnitKind,
    pub UnitTypeId,
    UnitTypeNames
);

/// Unit definitions stored in lexical key order and serialized as a named map.
pub type UnitCatalog = RuleCatalog<UnitDef, UnitTypeId>;

/// A map entry with a single lookup for an authored unit key.
pub type UnitEntry<'a> = RuleEntry<'a, UnitDef, UnitTypeId>;

impl UnitTypeNames {
    pub(crate) fn new(rules: &Ruleset) -> Arc<Self> {
        rules.units.names()
    }

    pub(crate) fn kind(self: &Arc<Self>, key: &str) -> UnitKind {
        self.resolve(key)
            .map_or_else(|| key.into(), |id| UnitKind(self.bound_key(id)))
    }
}

impl UnitCatalog {
    pub(crate) fn get_kind(&self, kind: &UnitKind) -> Option<&UnitDef> {
        self.get_by_key(&kind.0)
    }
}

pub(crate) struct CompiledUnits<'r> {
    names: Arc<UnitTypeNames>,
    entries: Vec<UnitType<'r>>,
    research: Vec<Vec<UnitResearch<'r>>>,
}

pub(crate) struct UnitType<'r> {
    pub(crate) definition: &'r UnitDef,
    pub(super) resource: Option<ResourceRequirement<'r>>,
    research_group: usize,
    unique: Option<&'r UniqueContent>,
    replacements: Vec<UnitReplacement<'r>>,
    upgrade: Option<UpgradeEdge<'r>>,
}

type UnitReplacement<'r> = (Option<UnitTypeId>, &'r UniqueContent);

enum UpgradeEdge<'r> {
    Installed(UnitTypeId),
    Undefined(Arc<[UnitReplacement<'r>]>),
}

pub(crate) struct CompiledUnitAccess<'a, 'r, 'p> {
    units: &'a CompiledUnits<'r>,
    construction: &'a CompiledConstruction<'r>,
    player: &'p Player,
    research: ResearchCompletions<'p>,
}

impl<'r> CompiledUnitAccess<'_, 'r, '_> {
    pub(crate) fn entry_for(&self, kind: &UnitKind) -> Option<(UnitTypeId, &UnitType<'r>)> {
        let id = kind.0.id_for(&self.units.names)?;
        self.units.get(id).map(|entry| (id, entry))
    }

    pub(crate) fn upgrade(&self, entry: &UnitType<'_>) -> Option<(UnitTypeId, &UnitType<'r>)> {
        let target = match entry.upgrade.as_ref()? {
            UpgradeEdge::Installed(base) => {
                self.units.entries[base.0].replacement_for(*base, self.player)
            }
            UpgradeEdge::Undefined(replacements) => {
                first_replacement(replacements, self.player).and_then(|(id, _)| *id)
            }
        }?;
        Some((target, &self.units.entries[target.0]))
    }

    pub(crate) fn kind(&self, id: UnitTypeId) -> UnitKind {
        self.units.kind(id)
    }

    pub(crate) fn research_status(&self, id: UnitTypeId, entry: &UnitType<'_>) -> (bool, bool) {
        let group = &self.units.research[id.0 / u64::BITS as usize][entry.research_group];
        (
            group.unlock.met(&self.research),
            group.obsolete.any_completed(&self.research),
        )
    }

    pub(crate) fn available_to_owner(&self, id: UnitTypeId, entry: &UnitType<'_>) -> bool {
        entry.available_to(id, self.player)
    }

    pub(crate) fn resource_requirement_met(&self, entry: &UnitType<'_>) -> bool {
        self.construction
            .meets_resource_requirement(self.player, entry.resource.as_ref())
    }
}

fn first_replacement<'a, 'r>(
    replacements: &'a [UnitReplacement<'r>],
    player: &Player,
) -> Option<&'a UnitReplacement<'r>> {
    // The first owned replacement in lexical order wins, even if it has no definition.
    replacements
        .iter()
        .find(|(_, unique)| civilization::owns(player, unique))
}

// Within each consecutive block of 64 dense IDs, definitions with the same
// research requirements share one test. Bit order preserves catalog order.
struct UnitResearch<'r> {
    unlock: ResearchPrerequisites<'r>,
    obsolete: ResearchPrerequisites<'r>,
    mask: u64,
}

impl<'r> CompiledUnits<'r> {
    pub(super) fn with_names(
        rules: &'r Ruleset,
        names: Arc<UnitTypeNames>,
        construction: &CompiledConstruction<'r>,
    ) -> Self {
        let names = if rules.units.has_names(&names) {
            names
        } else {
            UnitTypeNames::new(rules)
        };
        let mut research: Vec<Vec<UnitResearch<'r>>> = Vec::new();
        let mut entries = Vec::with_capacity(rules.units.len());
        for (id, definition) in rules.units.values().enumerate() {
            let bit = id % u64::BITS as usize;
            if bit == 0 {
                research.push(Vec::new());
            }
            let block = research.last_mut().expect("installed research block");
            let unlock = construction.compile_research(
                definition.requirements.technology.as_deref(),
                definition.requirements.civic.as_deref(),
            );
            let obsolete = construction.compile_research(
                definition.obsolete_technology.as_deref(),
                definition.obsolete_civic.as_deref(),
            );
            let mask = 1 << bit;
            let research_group = if let Some(index) = block
                .iter()
                .position(|group| group.unlock == unlock && group.obsolete == obsolete)
            {
                block[index].mask |= mask;
                index
            } else {
                let index = block.len();
                block.push(UnitResearch {
                    unlock,
                    obsolete,
                    mask,
                });
                index
            };
            entries.push(UnitType {
                definition,
                resource: construction
                    .compile_resource(definition.requirements.resource.as_deref()),
                research_group,
                unique: None,
                replacements: Vec::new(),
                upgrade: None,
            });
        }
        let mut undefined_replacements = BTreeMap::<&str, Vec<_>>::new();
        for (key, unique) in &rules.unique_content.items {
            if unique.kind != ContentKind::Unit {
                continue;
            }
            let id = names.resolve(key);
            if let Some(id) = id {
                entries[id.0].unique = Some(unique);
            }
            if let Some(base) = unique.replaces.as_deref() {
                if let Some(base) = names.resolve(base) {
                    entries[base.0].replacements.push((id, unique));
                } else {
                    undefined_replacements
                        .entry(base)
                        .or_default()
                        .push((id, unique));
                }
            }
        }
        let undefined_replacements: BTreeMap<_, Arc<[_]>> = undefined_replacements
            .into_iter()
            .map(|(base, replacements)| (base, replacements.into()))
            .collect();
        for entry in &mut entries {
            entry.upgrade = entry.definition.upgrades_to.as_deref().and_then(|base| {
                if let Some(id) = names.resolve(base) {
                    Some(UpgradeEdge::Installed(id))
                } else {
                    undefined_replacements
                        .get(base)
                        .cloned()
                        .map(UpgradeEdge::Undefined)
                }
            });
        }
        Self {
            names,
            entries,
            research,
        }
    }

    pub(super) fn access<'a, 'p>(
        &'a self,
        player: &'p Player,
        construction: &'a CompiledConstruction<'r>,
    ) -> CompiledUnitAccess<'a, 'r, 'p> {
        CompiledUnitAccess {
            units: self,
            construction,
            player,
            research: construction.research_completions(player),
        }
    }

    pub(crate) fn get(&self, id: UnitTypeId) -> Option<&UnitType<'r>> {
        self.entries.get(id.0)
    }

    pub(super) fn kind(&self, id: UnitTypeId) -> UnitKind {
        UnitKind(self.names.bound_key(id))
    }

    pub(super) fn eligible_with_research<'a>(
        &'a self,
        research: &'a ResearchCompletions<'_>,
    ) -> impl Iterator<Item = UnitTypeId> + 'a {
        self.research
            .iter()
            .enumerate()
            .flat_map(move |(block, groups)| {
                let mut available = 0_u64;
                for group in groups {
                    if group.unlock.met(research) && !group.obsolete.any_completed(research) {
                        available |= group.mask;
                    }
                }
                std::iter::from_fn(move || {
                    if available == 0 {
                        return None;
                    }
                    let index = block * u64::BITS as usize + available.trailing_zeros() as usize;
                    available &= available - 1;
                    Some(UnitTypeId(index))
                })
            })
    }
}

impl UnitType<'_> {
    pub(super) fn available_to(&self, id: UnitTypeId, player: &Player) -> bool {
        self.unique
            .is_none_or(|unique| unique.constructible && civilization::owns(player, unique))
            && self.replacement_for(id, player) == Some(id)
    }

    fn replacement_for(&self, id: UnitTypeId, player: &Player) -> Option<UnitTypeId> {
        first_replacement(&self.replacements, player)
            .map_or(Some(id), |(replacement, _)| *replacement)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::rule_keys::RuleKey;
    use crate::{
        model::{Unit, UnitStore},
        research::membership::Domains,
        resources::ResourceTypeNames,
    };
    use std::{cmp::Ordering, collections::HashSet};

    #[test]
    fn bound_kinds_use_checked_domains_and_keep_lexical_identity() {
        let rules_with_keys = |keys: &[&str]| Ruleset {
            units: keys
                .iter()
                .map(|&key| (key.into(), UnitDef::default()))
                .collect(),
            ..Ruleset::default()
        };
        let first = rules_with_keys(&["before", "shared"]);
        let matching = rules_with_keys(&["before", "shared"]);
        let second = rules_with_keys(&["shared", "wrong"]);
        let mut units = UnitStore::new();
        let first_names = units.bind_types(&first);
        let unit = units.insert(Unit {
            kind: "shared".into(),
            ..Unit::default()
        });
        let bound = units.get(unit).unwrap().kind.clone();
        let named = UnitKind::from("shared");
        assert_eq!(bound.0.bound_id(&first_names), Some(UnitTypeId(1)));
        assert_eq!(bound, named);
        assert_eq!(HashSet::from([bound.clone(), named]).len(), 1);
        assert_eq!(serde_json::to_string(&bound).unwrap(), "\"shared\"");
        assert_eq!(
            serde_json::from_str::<UnitKind>("\"shared\"").unwrap(),
            bound
        );

        let matching_names = units.bind_types(&matching);
        assert!(!Arc::ptr_eq(&first_names, &matching_names));
        assert!(matching.units.has_names(&matching_names));
        assert_eq!(
            units.get(unit).unwrap().kind.0.bound_id(&matching_names),
            Some(UnitTypeId(1))
        );
        assert_eq!(units.get(unit).unwrap().kind.0.bound_id(&first_names), None);

        let removed = units.insert(Unit {
            kind: "before".into(),
            ..Unit::default()
        });
        let second_names = units.bind_types(&second);
        assert_eq!(
            units.get(unit).unwrap().kind.0.bound_id(&second_names),
            Some(UnitTypeId(0))
        );
        let rebound = &units.get(unit).unwrap().kind;
        let wrong = second_names.kind("wrong");
        assert_eq!(&bound, rebound);
        assert_eq!(bound.cmp(rebound), Ordering::Equal);
        assert_eq!(bound.cmp(&wrong), Ordering::Less);
        assert_eq!(rebound.cmp(&wrong), Ordering::Less);
        assert_eq!(HashSet::from([bound.clone(), rebound.clone()]).len(), 1);
        let removed = &units.get(removed).unwrap().kind;
        assert_eq!(removed.as_str(), "before");
        assert!(matches!(removed.0, RuleKey::Named(_)));
        let compiled = CompiledUnits::with_names(
            &second,
            second_names,
            &CompiledConstruction::new(
                &second,
                Domains::new(&second),
                ResourceTypeNames::new(&second),
            ),
        );
        assert!(std::ptr::eq(
            compiled
                .get(bound.0.id_for(&compiled.names).unwrap())
                .unwrap()
                .definition,
            &second.units["shared"]
        ));
        assert!(removed.0.id_for(&compiled.names).is_none());
    }
}
