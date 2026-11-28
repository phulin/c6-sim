//! Dense project identities scoped to one installed ruleset.
use super::{
    ProjectDef, Ruleset,
    compiled_construction::{CompiledConstruction, Prerequisites},
    rule_keys::rule_kind,
};
use crate::{ids::Id, model::DistrictKind};
use std::{borrow::Borrow, sync::Arc};

rule_kind!(
    /// A project's ruleset key. Managed games share the installed project key table.
    ProjectKind,
    ProjectId,
    ProjectNames
);

impl Borrow<str> for ProjectKind {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq<str> for ProjectKind {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl ProjectNames {
    pub(crate) fn new(rules: &Ruleset) -> Arc<Self> {
        Self::from_map(&rules.projects)
    }

    pub(crate) fn matches(&self, rules: &Ruleset) -> bool {
        self.matches_map(&rules.projects)
    }
}

pub(crate) struct CompiledProjects<'r> {
    names: Arc<ProjectNames>,
    entries: Vec<ProjectType<'r>>,
}

pub(super) struct ProjectType<'r> {
    pub(super) definition: &'r ProjectDef,
    pub(super) prerequisites: Prerequisites<'r>,
    // The definition records whether an unresolved district was required.
    pub(super) required_district: Option<DistrictKind>,
}

impl<'r> CompiledProjects<'r> {
    pub(super) fn with_names(
        rules: &'r Ruleset,
        names: Arc<ProjectNames>,
        construction: &CompiledConstruction<'r>,
    ) -> Self {
        let names = if names.matches(rules) {
            names
        } else {
            ProjectNames::new(rules)
        };
        Self {
            names,
            entries: rules
                .projects
                .values()
                .map(|definition| ProjectType {
                    definition,
                    prerequisites: construction.compile(&definition.requirements),
                    required_district: definition
                        .district
                        .filter(|&kind| rules.districts.contains_key(kind)),
                })
                .collect(),
        }
    }

    pub(super) fn definition_for(&self, kind: &ProjectKind) -> Option<&'r ProjectDef> {
        Some(self.entry_for(kind)?.definition)
    }

    pub(super) fn entry_for(&self, kind: &ProjectKind) -> Option<&ProjectType<'r>> {
        self.get(kind.0.id_for(&self.names)?)
    }

    pub(super) fn get(&self, id: ProjectId) -> Option<&ProjectType<'r>> {
        self.entries.get(id.index())
    }

    pub(super) fn kind(&self, id: ProjectId) -> ProjectKind {
        ProjectKind(self.names.bound_key(id))
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (ProjectId, &ProjectType<'r>)> {
        self.entries
            .iter()
            .enumerate()
            .map(|(index, project)| (ProjectId::from_index(index), project))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        research::membership::Domains,
        resources::ResourceTypeNames,
        rules::rule_keys::RuleKey,
    };
    use std::collections::{BTreeMap, HashMap};

    #[test]
    fn project_identity_checks_domains_and_preserves_lexical_order() {
        let rules_with_keys = |keys: &[&str]| Ruleset {
            projects: keys
                .iter()
                .map(|&key| (key.into(), ProjectDef::default()))
                .collect(),
            ..Ruleset::default()
        };
        let first = rules_with_keys(&["aaa", "shared"]);
        let second = rules_with_keys(&["shared", "zzz"]);
        let first_names = ProjectNames::new(&first);
        let second_names = ProjectNames::new(&second);
        let named = ProjectKind::from("shared");
        let mut older = named.clone();
        let mut removed = ProjectKind::from("aaa");
        older.bind(&first_names);
        removed.bind(&first_names);
        let mut current = older.clone();
        current.bind(&second_names);

        assert_eq!(older.0.bound_id(&first_names), Some(ProjectId(1)));
        assert_eq!(current.0.bound_id(&second_names), Some(ProjectId(0)));
        assert_eq!(older.0.bound_id(&second_names), None);
        assert_eq!(older, current);
        assert_eq!(named, older);
        let last = ProjectKind(second_names.bound_key(ProjectId(1)));
        assert!(older < last);
        assert!(current < last);
        assert!(named < last);
        let costs = HashMap::from([(older.clone(), 40)]);
        assert_eq!(costs.get(&current), Some(&40));
        assert_eq!(costs.get(&named), Some(&40));
        assert_eq!(costs.get("shared"), Some(&40));
        let restrictions = BTreeMap::from([(last, false), (current, true)]);
        assert_eq!(restrictions.get(&older), Some(&true));
        assert_eq!(restrictions.get("shared"), Some(&true));
        assert_eq!(
            serde_json::to_string(&restrictions).unwrap(),
            r#"{"shared":true,"zzz":false}"#
        );

        removed.bind(&second_names);
        assert!(matches!(removed.0, RuleKey::Named(_)));
        assert_eq!(removed.as_str(), "aaa");
        let compiled = CompiledProjects::with_names(
            &second,
            second_names,
            &CompiledConstruction::new(
                &second,
                Domains::new(&second),
                ResourceTypeNames::new(&second),
            ),
        );
        assert!(std::ptr::eq(
            compiled.definition_for(&older).unwrap(),
            &second.projects["shared"]
        ));
        assert!(compiled.definition_for(&removed).is_none());
    }
}
