use super::{DecisionRules, Requirements, Ruleset, UnitDef};
use crate::{
    ids::Id,
    model::{Player, UnitKind},
    query,
    research::membership::{CivicId, CompletionLookup, Domain, Domains, TechnologyId},
    unit_economy,
};
use std::cell::OnceCell;

/// An ordinal in the installed resource catalog's lexical key order.
#[derive(Clone, Copy)]
struct ResourceTypeId(usize);

enum ResourceRequirement<'r> {
    Installed(ResourceTypeId),
    Named(&'r str),
}

enum ResearchRequirement<'r, I> {
    Installed { id: I, key: &'r str },
    Named(&'r str),
}

impl<'r, I: Id> ResearchRequirement<'r, I> {
    fn new(domain: &Domain<I>, key: &'r str) -> Self {
        domain
            .id(key)
            .map_or(Self::Named(key), |id| Self::Installed { id, key })
    }

    fn completed(&self, membership: &CompletionLookup<'_, I>) -> bool {
        match *self {
            Self::Installed { id, key } => membership.contains(id, || key),
            Self::Named(key) => membership.contains_undefined(key),
        }
    }
}

pub(super) struct ResearchPrerequisites<'r> {
    technology: Option<ResearchRequirement<'r, TechnologyId>>,
    civic: Option<ResearchRequirement<'r, CivicId>>,
}

impl ResearchPrerequisites<'_> {
    fn met(&self, research: &ResearchCompletions<'_>) -> bool {
        self.technology
            .as_ref()
            .is_none_or(|requirement| requirement.completed(&research.technologies))
            && self
                .civic
                .as_ref()
                .is_none_or(|requirement| requirement.completed(&research.civics))
    }

    fn any_completed(&self, research: &ResearchCompletions<'_>) -> bool {
        self.technology
            .as_ref()
            .is_some_and(|requirement| requirement.completed(&research.technologies))
            || self
                .civic
                .as_ref()
                .is_some_and(|requirement| requirement.completed(&research.civics))
    }
}

struct ResearchCompletions<'a> {
    technologies: CompletionLookup<'a, TechnologyId>,
    civics: CompletionLookup<'a, CivicId>,
}

pub(super) struct Prerequisites<'r> {
    research: ResearchPrerequisites<'r>,
    resource: Option<ResourceRequirement<'r>>,
}

struct NonUnitPrerequisites<'r> {
    key: &'r str,
    prerequisites: Prerequisites<'r>,
}

pub(super) struct CompiledConstruction<'r> {
    research: Domains,
    resource_keys: Vec<&'r str>,
    buildings: Vec<NonUnitPrerequisites<'r>>,
    projects: Vec<NonUnitPrerequisites<'r>>,
}

impl<'r> CompiledConstruction<'r> {
    pub(super) fn new(rules: &'r Ruleset, research: Domains) -> Self {
        let mut compiled = Self {
            research,
            resource_keys: rules.resources.keys().map(String::as_str).collect(),
            buildings: Vec::new(),
            projects: Vec::new(),
        };
        let prerequisites = |key: &'r str, requirements: &'r Requirements| NonUnitPrerequisites {
            key,
            prerequisites: compiled.compile(requirements),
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
        compiled.buildings = buildings;
        compiled.projects = projects;
        compiled
    }

    pub(super) fn compile(&self, requirements: &'r Requirements) -> Prerequisites<'r> {
        Prerequisites {
            research: self.compile_research(
                requirements.technology.as_deref(),
                requirements.civic.as_deref(),
            ),
            resource: requirements.resource.as_deref().map(|key| {
                self.resolve_resource(key).map_or(
                    ResourceRequirement::Named(key),
                    ResourceRequirement::Installed,
                )
            }),
        }
    }

    pub(super) fn compile_research(
        &self,
        technology: Option<&'r str>,
        civic: Option<&'r str>,
    ) -> ResearchPrerequisites<'r> {
        ResearchPrerequisites {
            technology: technology
                .map(|key| ResearchRequirement::new(&self.research.technologies, key)),
            civic: civic.map(|key| ResearchRequirement::new(&self.research.civics, key)),
        }
    }

    fn resolve_resource(&self, key: &str) -> Option<ResourceTypeId> {
        self.resource_keys
            .binary_search(&key)
            .ok()
            .map(ResourceTypeId)
    }

    fn research_completions<'a>(&self, player: &'a Player) -> ResearchCompletions<'a> {
        ResearchCompletions {
            technologies: player.technologies.lookup(&self.research.technologies),
            civics: player.civics.lookup(&self.research.civics),
        }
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
            let construction = &self.rules.construction;
            let mut available = vec![false; construction.resource_keys.len()];
            for (key, amount) in &player.resources {
                if *amount > 0
                    && let Some(id) = construction.resolve_resource(key)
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
    ) -> impl Iterator<Item = (UnitKind, &'r UnitDef)> {
        self.eligible_units
            .get_or_init(|| {
                let research = self.rules.construction.research_completions(player);
                self.rules
                    .units
                    .iter()
                    .filter(|(id, unit)| {
                        unit_economy::can_recruit_definition(
                            || unit.prerequisites.research.met(&research),
                            || unit.obsolete.any_completed(&research),
                            || {
                                self.meets_resource_requirement(
                                    player,
                                    unit.prerequisites.resource.as_ref(),
                                )
                            },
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
                (self.rules.units.kind(*id), unit.definition)
            })
    }

    pub(crate) fn eligible_buildings<'b>(
        &'b self,
        player: &'b Player,
    ) -> impl Iterator<Item = &'r str> + 'b {
        self.eligible_non_units(player, &self.rules.construction.buildings)
    }

    pub(crate) fn eligible_projects<'b>(
        &'b self,
        player: &'b Player,
    ) -> impl Iterator<Item = &'r str> + 'b {
        self.eligible_non_units(player, &self.rules.construction.projects)
    }

    fn eligible_non_units<'b>(
        &'b self,
        player: &'b Player,
        entries: &'b [NonUnitPrerequisites<'r>],
    ) -> impl Iterator<Item = &'r str> + 'b {
        let research = self.rules.construction.research_completions(player);
        entries.iter().filter_map(move |entry| {
            (entry.prerequisites.research.met(&research)
                && self.meets_resource_requirement(player, entry.prerequisites.resource.as_ref()))
            .then_some(entry.key)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        research::planning::Compiled,
        rules::{BuildingDef, ProjectDef, ResearchDef, compiled_units::UnitTypeNames},
        setup::{GameConfig, new_game},
    };

    #[test]
    fn compiled_research_checks_bound_named_and_foreign_completions() {
        let mut rules = Ruleset::default();
        rules
            .technologies
            .insert("required_tech".into(), ResearchDef::default());
        rules
            .civics
            .insert("obsolete_civic".into(), ResearchDef::default());
        let prerequisites = Requirements {
            technology: Some("required_tech".into()),
            civic: Some("required_civic".into()),
            ..Requirements::default()
        };
        rules.units.insert(
            "unit".into(),
            UnitDef {
                requirements: prerequisites.clone(),
                obsolete_civic: Some("obsolete_civic".into()),
                obsolete_technology: Some("obsolete_tech".into()),
                ..UnitDef::default()
            },
        );
        rules.buildings.insert(
            "building".into(),
            BuildingDef {
                requirements: prerequisites.clone(),
                ..BuildingDef::default()
            },
        );
        rules.projects.insert(
            "project".into(),
            ProjectDef {
                requirements: prerequisites,
                ..ProjectDef::default()
            },
        );
        let mut game = new_game(&Ruleset::stock(), GameConfig::default()).unwrap();
        let actor = game.active_player;
        let research = Compiled::new(&rules, &game);
        let decision_rules =
            DecisionRules::new(&rules, UnitTypeNames::new(&rules), research.domains());
        let check = |player: &Player, eligible: (bool, bool)| {
            let catalog = ConstructionCatalog::new(&decision_rules);
            assert_eq!(
                (
                    catalog.eligible_units(player).next().is_some(),
                    catalog.eligible_buildings(player).next().is_some()
                ),
                eligible
            );
            assert_eq!(
                catalog.eligible_projects(player).next().is_some(),
                eligible.1
            );
        };

        let player = game.players.get_mut(actor).unwrap();
        player.technologies.insert("required_tech".into());
        check(player, (false, false));
        player.civics.insert("required_civic".into());
        check(player, (true, true));

        research.bind_completions(&mut game);
        let player = game.players.get_mut(actor).unwrap();
        let memberships = decision_rules.construction.research_completions(player);
        assert!(matches!(
            memberships.technologies,
            CompletionLookup::Bound(_)
        ));
        assert!(matches!(memberships.civics, CompletionLookup::Bound(_)));
        check(player, (true, true));
        player.civics.insert("obsolete_civic".into());
        check(player, (false, true));
        player.civics.remove("obsolete_civic");
        player.technologies.insert("obsolete_tech".into());
        check(player, (false, true));
        player.technologies.remove("obsolete_tech");

        // A foreign technology takes the ordinal of the required technology.
        // The formerly undefined civic also has a definition in the foreign rules.
        let mut foreign = rules.clone();
        foreign.technologies.remove("required_tech");
        foreign
            .technologies
            .insert("foreign_tech".into(), ResearchDef::default());
        foreign
            .civics
            .insert("required_civic".into(), ResearchDef::default());
        let player = game.players.get_mut(actor).unwrap();
        player.technologies.remove("required_tech");
        player.technologies.insert("foreign_tech".into());
        Compiled::new(&foreign, &game).bind_completions(&mut game);
        let player = game.players.get_mut(actor).unwrap();
        check(player, (false, false));
        player.technologies.insert("required_tech".into());
        check(player, (true, true));
    }
}
