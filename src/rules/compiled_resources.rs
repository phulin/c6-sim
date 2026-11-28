//! Stock resource identities and construction requirements.
use super::{
    ResourceClass, ResourceDef, Ruleset,
    compiled_construction::ResearchRequirement,
    stock_kinds::{KindMap, stock_kind},
};
use crate::{
    model::Player,
    research::membership::{Domain, MembershipLookup, TechnologyId},
};
use std::{collections::BTreeSet, sync::Arc};

stock_kind!(
    /// A stock map deposit or resource balance.
    ResourceKind, "resource" {
        Aluminum = "aluminum",
        Amber = "amber",
        Bananas = "bananas",
        Cattle = "cattle",
        Cinnamon = "cinnamon",
        Citrus = "citrus",
        Cloves = "cloves",
        Coal = "coal",
        Cocoa = "cocoa",
        Coffee = "coffee",
        Copper = "copper",
        Cosmetics = "cosmetics",
        Cotton = "cotton",
        Crabs = "crabs",
        Deer = "deer",
        Diamonds = "diamonds",
        Dyes = "dyes",
        Fish = "fish",
        Furs = "furs",
        Gypsum = "gypsum",
        Honey = "honey",
        Horses = "horses",
        Incense = "incense",
        Iron = "iron",
        Ivory = "ivory",
        Jade = "jade",
        Jeans = "jeans",
        Maize = "maize",
        Marble = "marble",
        Mercury = "mercury",
        Niter = "niter",
        Oil = "oil",
        Olives = "olives",
        Pearls = "pearls",
        Perfume = "perfume",
        Rice = "rice",
        Salt = "salt",
        Sheep = "sheep",
        Silk = "silk",
        Silver = "silver",
        Spices = "spices",
        Stone = "stone",
        Sugar = "sugar",
        Tea = "tea",
        Tobacco = "tobacco",
        Toys = "toys",
        Truffles = "truffles",
        Turtles = "turtles",
        Uranium = "uranium",
        Whales = "whales",
        Wheat = "wheat",
        Wine = "wine",
    }
);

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

    pub(crate) fn without_research_domain(definition: &'r ResourceDef) -> Self {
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
    entries: KindMap<ResourceKind, ResourceConstruction<'r>>,
}

impl<'r> CompiledResources<'r> {
    pub(super) fn new(rules: &'r Ruleset, technologies: &Domain<TechnologyId>) -> Self {
        let entries = rules
            .resources
            .iter()
            .map(|(kind, definition)| {
                let construction = ResourceConstruction::new(definition, |key| {
                    ResearchRequirement::new(technologies, key)
                });
                (kind, construction)
            })
            .collect();
        Self { entries }
    }

    pub(crate) fn construction(&self, kind: ResourceKind) -> Option<ResourceConstruction<'r>> {
        self.entries.get(kind).copied()
    }
}

/// Resource reveal requirements for the immutable rules of a publication session.
pub(crate) struct ResourceRevealRequirements<'r> {
    technologies: Option<Arc<Domain<TechnologyId>>>,
    requirements: Vec<(ResourceKind, ResearchRequirement<'r, TechnologyId>)>,
}

pub(crate) struct HiddenResources([bool; ResourceKind::ALL.len()]);

impl Default for HiddenResources {
    fn default() -> Self {
        Self([false; ResourceKind::ALL.len()])
    }
}

impl HiddenResources {
    pub(crate) fn contains(&self, kind: ResourceKind) -> bool {
        self.0[kind.index()]
    }
}

impl<'r> ResourceRevealRequirements<'r> {
    pub(crate) fn new(rules: &'r Ruleset, technologies: Arc<Domain<TechnologyId>>) -> Self {
        Self::from_rules(rules, Some(technologies))
    }

    pub(crate) fn without_research_domain(rules: &'r Ruleset) -> Self {
        Self::from_rules(rules, None)
    }

    fn from_rules(rules: &'r Ruleset, technologies: Option<Arc<Domain<TechnologyId>>>) -> Self {
        let requirements = rules
            .resources
            .iter()
            .filter_map(|(kind, definition)| {
                let technology = definition.reveal_technology.as_deref()?;
                let requirement = technologies
                    .as_ref()
                    .map_or(ResearchRequirement::Named(technology), |domain| {
                        ResearchRequirement::new(domain, technology)
                    });
                Some((kind, requirement))
            })
            .collect();
        Self {
            technologies,
            requirements,
        }
    }

    pub(crate) fn collect_hidden(
        &self,
        player: &Player,
        grants: Option<&BTreeSet<ResourceKind>>,
        hidden: &mut HiddenResources,
    ) {
        let membership = self
            .technologies
            .as_ref()
            .map_or(MembershipLookup::ByName(&player.technologies), |domain| {
                player.technologies.lookup(domain)
            });
        hidden.0.fill(false);
        for &(kind, requirement) in &self.requirements {
            hidden.0[kind.index()] = !requirement.completed(&membership)
                && !grants.is_some_and(|grants| grants.contains(&kind));
        }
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
    fn reveal_requirements_use_current_technologies_across_edited_rules() {
        let mut original = Ruleset::default();
        original
            .technologies
            .insert("old_reveal".into(), Default::default());
        original.resources.insert(
            ResourceKind::Iron,
            ResourceDef {
                reveal_technology: Some("old_reveal".into()),
                ..Default::default()
            },
        );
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
        edited
            .resources
            .get_mut(ResourceKind::Iron)
            .unwrap()
            .reveal_technology = Some("new_reveal".into());
        edited
            .resources
            .insert(ResourceKind::Wheat, ResourceDef::default());
        edited.resources.insert(
            ResourceKind::Coal,
            ResourceDef {
                reveal_technology: Some("old_reveal".into()),
                ..Default::default()
            },
        );
        let research = Compiled::new(&edited, &game);
        let domains = research.domains();
        assert_eq!(
            original_research.domains().technologies.id("old_reveal"),
            domains.technologies.id("new_reveal")
        );

        // The old completion is outside the edited domain. Rebinding keeps it as a name.
        let requirements = ResourceRevealRequirements::new(&edited, domains.technologies);
        let check = |game: &Game| {
            let mut hidden = HiddenResources::default();
            let player = game.players.get(actor).unwrap();
            requirements.collect_hidden(player, None, &mut hidden);
            assert!(hidden.contains(ResourceKind::Iron));
            assert!(!hidden.contains(ResourceKind::Wheat));
            assert!(!hidden.contains(ResourceKind::Coal));

            let grants = BTreeSet::from([ResourceKind::Iron]);
            requirements.collect_hidden(player, Some(&grants), &mut hidden);
            assert!(!hidden.contains(ResourceKind::Iron));
        };
        check(&game);
        research.bind_membership(&mut game);
        check(&game);
        Compiled::unbind_membership(&mut game);
        check(&game);
    }
}
