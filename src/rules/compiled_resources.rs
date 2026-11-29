//! Stock resource identities and construction requirements.
use super::{
    ResourceClass, ResourceDef, Ruleset,
    stock_kinds::{KindMap, stock_kind},
};
use crate::research::membership::{ResearchMembership, TechnologyId};
use std::collections::BTreeMap;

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
pub(crate) struct ResourceConstruction {
    pub(crate) class: ResourceClass,
    harvest: Option<TechnologyId>,
    reveal: Option<TechnologyId>,
}

impl ResourceConstruction {
    pub(crate) fn new(definition: &ResourceDef) -> Self {
        Self {
            class: definition.class,
            harvest: definition
                .harvest
                .as_ref()
                .map(|harvest| harvest.technology),
            reveal: definition.reveal_technology,
        }
    }

    pub(crate) fn can_harvest(&self, technologies: &ResearchMembership<TechnologyId>) -> bool {
        self.harvest
            .as_ref()
            .is_some_and(|id| technologies.contains(id))
    }

    pub(crate) fn hidden_by_technology(
        &self,
        technologies: &ResearchMembership<TechnologyId>,
    ) -> bool {
        self.reveal
            .as_ref()
            .is_some_and(|id| !technologies.contains(id))
    }
}

pub(crate) struct CompiledResources {
    entries: KindMap<ResourceKind, ResourceConstruction>,
}

impl CompiledResources {
    pub(super) fn new(rules: &Ruleset) -> Self {
        let entries = rules
            .resources
            .iter()
            .map(|(kind, definition)| (kind, ResourceConstruction::new(definition)))
            .collect();
        Self { entries }
    }

    pub(crate) fn construction(&self, kind: ResourceKind) -> Option<ResourceConstruction> {
        self.entries.get(kind).copied()
    }
}

/// Resource reveal requirements for the immutable rules of a publication session.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct ResourceRevealRequirements {
    requirements: Vec<(ResourceKind, TechnologyId)>,
    by_technology: BTreeMap<TechnologyId, ResourceMask>,
}

/// A set of typed resources used to decide what a plot can disclose.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ResourceMask(u64);

impl ResourceMask {
    fn bit(kind: ResourceKind) -> u64 {
        const { assert!(ResourceKind::ALL.len() <= u64::BITS as usize) };
        1 << kind.index()
    }

    pub(crate) fn contains(self, kind: ResourceKind) -> bool {
        self.0 & Self::bit(kind) != 0
    }

    pub(crate) fn release(&mut self, resources: Self) -> bool {
        let remained = self.0 & !resources.0;
        let changed = remained != self.0;
        self.0 = remained;
        changed
    }
}

impl FromIterator<ResourceKind> for ResourceMask {
    fn from_iter<T: IntoIterator<Item = ResourceKind>>(resources: T) -> Self {
        let mut mask = Self::default();
        for kind in resources {
            mask.0 |= Self::bit(kind);
        }
        mask
    }
}

impl ResourceRevealRequirements {
    pub(crate) fn new(rules: &Ruleset) -> Self {
        let mut requirements = Vec::new();
        let mut by_technology = BTreeMap::<_, ResourceMask>::new();
        for (kind, definition) in rules.resources.iter() {
            if let Some(technology) = definition.reveal_technology {
                requirements.push((kind, technology));
                by_technology.entry(technology).or_default().0 |= ResourceMask::bit(kind);
            }
        }
        Self {
            requirements,
            by_technology,
        }
    }

    pub(crate) fn unlocked_by(&self, technology: TechnologyId) -> ResourceMask {
        self.by_technology
            .get(&technology)
            .copied()
            .unwrap_or_default()
    }

    pub(crate) fn hidden(
        &self,
        technologies: &ResearchMembership<TechnologyId>,
        grants: ResourceMask,
    ) -> ResourceMask {
        self.requirements
            .iter()
            .filter(|(kind, requirement)| {
                !technologies.contains(requirement) && !grants.contains(*kind)
            })
            .map(|&(kind, _)| kind)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::Game,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn reveal_requirements_use_current_technologies_across_edited_rules() {
        let mut original = Ruleset::default();
        original
            .technologies
            .insert(TechnologyId::BronzeWorking.into(), Default::default());
        original.resources.insert(
            ResourceKind::Iron,
            ResourceDef {
                reveal_technology: Some(TechnologyId::BronzeWorking),
                ..Default::default()
            },
        );
        let mut game = new_game(&Ruleset::stock(), GameConfig::default()).unwrap();
        let actor = game.active_player;
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert(TechnologyId::BronzeWorking);

        let mut edited = original.clone();
        edited.technologies.clear();
        edited
            .technologies
            .insert(TechnologyId::IronWorking.into(), Default::default());
        edited
            .resources
            .get_mut(ResourceKind::Iron)
            .unwrap()
            .reveal_technology = Some(TechnologyId::IronWorking);
        edited
            .resources
            .insert(ResourceKind::Wheat, ResourceDef::default());
        edited.resources.insert(
            ResourceKind::Coal,
            ResourceDef {
                reveal_technology: Some(TechnologyId::BronzeWorking),
                ..Default::default()
            },
        );
        let requirements = ResourceRevealRequirements::new(&edited);
        let check = |game: &Game| {
            let player = game.players.get(actor).unwrap();
            let hidden = requirements.hidden(&player.technologies, ResourceMask::default());
            assert!(hidden.contains(ResourceKind::Iron));
            assert!(!hidden.contains(ResourceKind::Wheat));
            assert!(!hidden.contains(ResourceKind::Coal));

            let grants = [ResourceKind::Iron].into_iter().collect();
            let hidden = requirements.hidden(&player.technologies, grants);
            assert!(!hidden.contains(ResourceKind::Iron));
        };
        check(&game);
        let restored = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        check(&restored);
    }
}
