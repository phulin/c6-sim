//! Dense resource identities shared by plot deposits and player balances.
use super::{
    ResourceClass, ResourceDef, Ruleset, compiled_construction::ResearchRequirement,
    rule_keys::rule_kind,
};
use crate::{
    ids::Id,
    model::{Key, Player},
    research::membership::{Domain, MembershipLookup, TechnologyId},
};
use std::{collections::BTreeSet, sync::Arc};

rule_kind!(
    /// A plot deposit's ruleset key, stored by ordinal in an installed catalog.
    ResourceKind,
    ResourceTypeId,
    ResourceTypeNames
);

impl ResourceTypeNames {
    pub(crate) fn new(rules: &Ruleset) -> Arc<Self> {
        Self::from_map(&rules.resources)
    }

    pub(crate) fn matches(&self, rules: &Ruleset) -> bool {
        self.matches_map(&rules.resources)
    }

    pub(crate) fn kind(self: &Arc<Self>, id: ResourceTypeId) -> ResourceKind {
        ResourceKind(self.bound_key(id))
    }
}

impl ResourceKind {
    pub(crate) fn id_for(&self, names: &Arc<ResourceTypeNames>) -> Option<ResourceTypeId> {
        self.0.id_for(names)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ResourceConstruction<'r> {
    pub(crate) class: ResourceClass,
    harvest: Option<ResearchRequirement<'r, TechnologyId>>,
    reveal: Option<ResearchRequirement<'r, TechnologyId>>,
}

impl<'r> ResourceConstruction<'r> {
    fn new(
        definition: &'r ResourceDef,
        requirement: impl Fn(&'r str) -> ResearchRequirement<'r, TechnologyId>,
    ) -> Self {
        Self {
            class: definition.class,
            harvest: definition
                .harvest
                .as_ref()
                .map(|harvest| requirement(&harvest.technology)),
            reveal: definition.reveal_technology.as_deref().map(requirement),
        }
    }

    pub(crate) fn by_name(definition: &'r ResourceDef) -> Self {
        Self::new(definition, ResearchRequirement::Named)
    }

    pub(crate) fn can_harvest(&self, technologies: &MembershipLookup<'_, TechnologyId>) -> bool {
        self.harvest
            .is_some_and(|requirement| requirement.completed(technologies))
    }

    pub(crate) fn hidden_by_technology(
        &self,
        technologies: &MembershipLookup<'_, TechnologyId>,
    ) -> bool {
        self.reveal
            .is_some_and(|requirement| !requirement.completed(technologies))
    }
}

pub(crate) struct CompiledResources<'r> {
    pub(super) names: Arc<ResourceTypeNames>,
    entries: Box<[ResourceConstruction<'r>]>,
}

impl<'r> CompiledResources<'r> {
    pub(super) fn new(
        rules: &'r Ruleset,
        names: Arc<ResourceTypeNames>,
        technologies: &Domain<TechnologyId>,
    ) -> Self {
        Self {
            names: if names.matches(rules) {
                names
            } else {
                ResourceTypeNames::new(rules)
            },
            entries: rules
                .resources
                .values()
                .map(|definition| {
                    ResourceConstruction::new(definition, |key| {
                        ResearchRequirement::new(technologies, key)
                    })
                })
                .collect(),
        }
    }

    pub(crate) fn construction(&self, kind: &ResourceKind) -> Option<ResourceConstruction<'r>> {
        let id = kind.id_for(&self.names)?;
        self.entries.get(id.index()).copied()
    }

    pub(crate) fn construction_by_key(&self, key: &str) -> Option<ResourceConstruction<'r>> {
        let id = self.names.resolve(key)?;
        self.entries.get(id.index()).copied()
    }
}

/// Resource reveal requirements for the immutable rules of a publication session.
pub(crate) struct ResourceRevealRequirements<'r> {
    resource_names: Option<Arc<ResourceTypeNames>>,
    technologies: Option<Arc<Domain<TechnologyId>>>,
    requirements: Vec<ResourceRevealRequirement<'r>>,
}

struct ResourceRevealRequirement<'r> {
    name: &'r str,
    resource_id: Option<ResourceTypeId>,
    technology: ResearchRequirement<'r, TechnologyId>,
}

#[derive(Default)]
pub(crate) struct HiddenResources<'r> {
    by_id: Vec<bool>,
    by_name: Vec<&'r str>,
}

impl<'r> ResourceRevealRequirements<'r> {
    pub(crate) fn new(
        rules: &'r Ruleset,
        resource_names: Arc<ResourceTypeNames>,
        technologies: Arc<Domain<TechnologyId>>,
    ) -> Self {
        Self::from_rules(rules, Some(resource_names), Some(technologies))
    }

    pub(crate) fn by_name(rules: &'r Ruleset) -> Self {
        Self::from_rules(rules, None, None)
    }

    fn from_rules(
        rules: &'r Ruleset,
        resource_names: Option<Arc<ResourceTypeNames>>,
        technologies: Option<Arc<Domain<TechnologyId>>>,
    ) -> Self {
        let requirements = rules
            .resources
            .iter()
            .filter_map(|(resource, definition)| {
                let technology = definition.reveal_technology.as_deref()?;
                Some(ResourceRevealRequirement {
                    name: resource,
                    resource_id: resource_names
                        .as_ref()
                        .and_then(|names| names.resolve(resource)),
                    technology: technologies
                        .as_ref()
                        .map_or(ResearchRequirement::Named(technology), |domain| {
                            ResearchRequirement::new(domain, technology)
                        }),
                })
            })
            .collect();
        Self {
            resource_names,
            technologies,
            requirements,
        }
    }

    pub(crate) fn collect_hidden(
        &self,
        player: &Player,
        grants: Option<&BTreeSet<Key>>,
        hidden: &mut HiddenResources<'r>,
    ) {
        let membership = self
            .technologies
            .as_ref()
            .map_or(MembershipLookup::ByName(&player.technologies), |domain| {
                player.technologies.lookup(domain)
            });
        hidden.by_id.resize(
            self.resource_names
                .as_ref()
                .map_or(0, |names| names.keys().len()),
            false,
        );
        hidden.by_id.fill(false);
        hidden.by_name.clear();
        for requirement in &self.requirements {
            if !requirement.technology.completed(&membership)
                && !grants.is_some_and(|grants| grants.contains(requirement.name))
            {
                hidden.by_name.push(requirement.name);
                if let Some(id) = requirement.resource_id {
                    hidden.by_id[id.index()] = true;
                }
            }
        }
    }

    pub(crate) fn is_hidden(&self, kind: &ResourceKind, hidden: &HiddenResources<'_>) -> bool {
        if let Some(id) = self
            .resource_names
            .as_ref()
            .and_then(|names| kind.0.bound_id(names))
        {
            return hidden.by_id[id.index()];
        }
        hidden.by_name.contains(&kind.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::Game,
        research::planning::Compiled,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn reveal_requirements_use_current_names_across_edited_catalogs() {
        let mut original = Ruleset::default();
        original
            .technologies
            .insert("old_reveal".into(), Default::default());
        original.resources.insert(
            "ore".into(),
            ResourceDef {
                reveal_technology: Some("old_reveal".into()),
                ..Default::default()
            },
        );
        let original_names = ResourceTypeNames::new(&original);
        let old_ore = original_names.kind(original_names.resolve("ore").unwrap());
        let mut game = new_game(&Ruleset::stock(), GameConfig::default()).unwrap();
        let actor = game.active_player;
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert("old_reveal".into());
        let original_research = Compiled::new(&original, &game);
        original_research.bind_membership(&mut game);

        let mut edited = original.clone();
        edited.technologies.clear();
        edited
            .technologies
            .insert("new_reveal".into(), Default::default());
        edited.resources.get_mut("ore").unwrap().reveal_technology = Some("new_reveal".into());
        edited
            .resources
            .insert("bonus".into(), ResourceDef::default());
        edited.resources.insert(
            "reassigned".into(),
            ResourceDef {
                reveal_technology: Some("old_reveal".into()),
                ..Default::default()
            },
        );
        let names = ResourceTypeNames::new(&edited);
        let bonus = names.kind(names.resolve("bonus").unwrap());
        let bound_ore = names.kind(names.resolve("ore").unwrap());
        let reassigned = names.kind(names.resolve("reassigned").unwrap());
        assert_eq!(
            old_ore.0.bound_id(&original_names),
            bonus.0.bound_id(&names)
        );
        let research = Compiled::new(&edited, &game);
        let domains = research.domains();
        assert_eq!(
            original_research.domains().technologies.id("old_reveal"),
            domains.technologies.id("new_reveal")
        );

        // The old completion is outside the edited domain. Rebinding keeps it as a name.
        let requirements = ResourceRevealRequirements::new(&edited, names, domains.technologies);
        let check = |game: &Game| {
            let mut hidden = HiddenResources::default();
            let player = game.players.get(actor).unwrap();
            requirements.collect_hidden(player, None, &mut hidden);
            assert!(requirements.is_hidden(&old_ore, &hidden));
            assert!(requirements.is_hidden(&bound_ore, &hidden));
            assert!(!requirements.is_hidden(&bonus, &hidden));
            assert!(!requirements.is_hidden(&reassigned, &hidden));

            let grants = BTreeSet::from(["ore".into()]);
            requirements.collect_hidden(player, Some(&grants), &mut hidden);
            assert!(!requirements.is_hidden(&old_ore, &hidden));
            assert!(!requirements.is_hidden(&bound_ore, &hidden));
        };
        check(&game);
        research.bind_membership(&mut game);
        check(&game);
        Compiled::unbind_membership(&mut game);
        check(&game);
    }
}
