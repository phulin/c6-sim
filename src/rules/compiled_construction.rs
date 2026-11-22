use super::{DecisionRules, Requirements, Ruleset, UnitDef};
use crate::{model::Player, query, unit_economy};
use std::cell::OnceCell;

/// An ordinal in the installed resource catalog's lexical key order.
#[derive(Clone, Copy)]
pub(super) struct ResourceTypeId(usize);

pub(super) enum ResourceRequirement<'r> {
    Installed(ResourceTypeId),
    Named(&'r str),
}

struct NonUnitPrerequisites<'r> {
    key: &'r str,
    requirements: &'r Requirements,
    resource: Option<ResourceRequirement<'r>>,
}

pub(super) struct ConstructionResources<'r> {
    keys: Vec<&'r str>,
    buildings: Vec<NonUnitPrerequisites<'r>>,
    projects: Vec<NonUnitPrerequisites<'r>>,
}

impl<'r> ConstructionResources<'r> {
    pub(super) fn new(rules: &'r Ruleset) -> Self {
        let mut resources = Self {
            keys: rules.resources.keys().map(String::as_str).collect(),
            buildings: Vec::new(),
            projects: Vec::new(),
        };
        let prerequisites = |key: &'r str, requirements: &'r Requirements| NonUnitPrerequisites {
            key,
            requirements,
            resource: resources.compile(requirements),
        };
        let buildings = rules
            .buildings
            .iter()
            .map(|(key, def)| prerequisites(key, &def.requirements))
            .collect();
        let projects = rules
            .projects
            .iter()
            .map(|(key, def)| prerequisites(key, &def.requirements))
            .collect();
        resources.buildings = buildings;
        resources.projects = projects;
        resources
    }

    pub(super) fn compile(
        &self,
        requirements: &'r Requirements,
    ) -> Option<ResourceRequirement<'r>> {
        requirements.resource.as_deref().map(|key| {
            self.resolve(key).map_or(
                ResourceRequirement::Named(key),
                ResourceRequirement::Installed,
            )
        })
    }

    fn resolve(&self, key: &str) -> Option<ResourceTypeId> {
        self.keys.binary_search(&key).ok().map(ResourceTypeId)
    }
}

/// Owner-wide construction facts shared by observations and action discovery
/// for one decision. The observed owner includes connected luxury availability.
pub(crate) struct ConstructionCatalog<'a, 'r> {
    rules: &'a DecisionRules<'r>,
    available_resources: OnceCell<Vec<bool>>,
    eligible_units: OnceCell<Vec<super::compiled_units::UnitTypeId>>,
}

impl<'a, 'r> ConstructionCatalog<'a, 'r> {
    pub(crate) fn new(rules: &'a DecisionRules<'r>) -> Self {
        Self {
            rules,
            available_resources: OnceCell::new(),
            eligible_units: OnceCell::new(),
        }
    }

    fn available_resources(&self, player: &Player) -> &[bool] {
        self.available_resources.get_or_init(|| {
            let resources = &self.rules.construction_resources;
            let mut available = vec![false; resources.keys.len()];
            for (key, amount) in &player.resources {
                if *amount > 0
                    && let Some(id) = resources.resolve(key)
                {
                    available[id.0] = true;
                }
            }
            available
        })
    }

    fn meets_resource_requirement(
        &self,
        player: &Player,
        requirement: Option<&ResourceRequirement<'_>>,
    ) -> bool {
        match requirement {
            Some(ResourceRequirement::Installed(id)) => self.available_resources(player)[id.0],
            Some(ResourceRequirement::Named(key)) => query::has_resource(player, key),
            None => true,
        }
    }

    pub(crate) fn eligible_units(
        &self,
        player: &Player,
    ) -> impl Iterator<Item = (&'r str, &'r UnitDef)> {
        self.eligible_units
            .get_or_init(|| {
                self.rules
                    .units
                    .iter()
                    .filter(|(id, unit)| {
                        unit_economy::can_recruit_definition(
                            player,
                            unit.definition,
                            || self.meets_resource_requirement(player, unit.resource.as_ref()),
                            || unit.available_to(*id, player),
                        )
                    })
                    .map(|(id, _)| id)
                    .collect()
            })
            .iter()
            .map(|id| {
                let unit = self
                    .rules
                    .units
                    .get(*id)
                    .expect("eligible unit in installed catalog");
                (unit.key, unit.definition)
            })
    }

    pub(crate) fn eligible_buildings<'b>(
        &'b self,
        player: &'b Player,
    ) -> impl Iterator<Item = &'r str> + 'b {
        self.eligible_non_units(player, &self.rules.construction_resources.buildings)
    }

    pub(crate) fn eligible_projects<'b>(
        &'b self,
        player: &'b Player,
    ) -> impl Iterator<Item = &'r str> + 'b {
        self.eligible_non_units(player, &self.rules.construction_resources.projects)
    }

    fn eligible_non_units<'b>(
        &'b self,
        player: &'b Player,
        entries: &'b [NonUnitPrerequisites<'r>],
    ) -> impl Iterator<Item = &'r str> + 'b {
        entries.iter().filter_map(move |entry| {
            (query::research_requirements_met(player, entry.requirements)
                && self.meets_resource_requirement(player, entry.resource.as_ref()))
            .then_some(entry.key)
        })
    }
}
