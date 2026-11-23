use super::{
    BuildingDef, DecisionRules, DistrictDef, ProjectDef, Requirements, Ruleset, UnitDef, WonderDef,
    compiled_buildings::BuildingTypeId, compiled_projects::ProjectId,
    compiled_resources::CompiledResources,
};
use crate::{
    ids::Id,
    model::{BuildingKind, DistrictKind, Player, ProjectKind, UnitKind, WonderKind},
    query,
    research::membership::{CivicId, Domain, Domains, MembershipLookup, TechnologyId},
    resources::{ResourceTypeId, ResourceTypeNames},
    unit_economy,
};
use std::{cell::OnceCell, sync::Arc};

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

    fn completed(&self, membership: &MembershipLookup<'_, I>) -> bool {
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
    technologies: MembershipLookup<'a, TechnologyId>,
    civics: MembershipLookup<'a, CivicId>,
}

pub(super) struct Prerequisites<'r> {
    research: ResearchPrerequisites<'r>,
    resource: Option<ResourceRequirement<'r>>,
}

pub(super) struct CompiledConstruction<'r> {
    research: Domains,
    resources: CompiledResources<'r>,
    buildings: Vec<(&'r BuildingDef, Prerequisites<'r>)>,
}

impl<'r> CompiledConstruction<'r> {
    pub(super) fn new(
        rules: &'r Ruleset,
        research: Domains,
        resource_names: Arc<ResourceTypeNames>,
    ) -> Self {
        let mut compiled = Self {
            research,
            resources: CompiledResources::new(rules, resource_names),
            buildings: Vec::new(),
        };
        let buildings = rules
            .buildings
            .values()
            .map(|def| (def, compiled.compile(&def.requirements)))
            .collect();
        compiled.buildings = buildings;
        compiled
    }

    pub(super) fn compile(&self, requirements: &'r Requirements) -> Prerequisites<'r> {
        Prerequisites {
            research: self.compile_research(
                requirements.technology.as_deref(),
                requirements.civic.as_deref(),
            ),
            resource: requirements.resource.as_deref().map(|key| {
                self.resources.names.resolve(key).map_or(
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
    eligible_units: OnceCell<Vec<super::compiled_units::UnitTypeId>>,
    eligible_projects: OnceCell<Vec<ProjectId>>,
}

impl<'a, 'r> ConstructionCatalog<'a, 'r> {
    pub(crate) fn improvements(
        &self,
    ) -> &'a super::compiled_improvements::CompiledImprovements<'r> {
        &self.rules.improvements
    }

    pub(crate) fn resources(&self) -> &'a CompiledResources<'r> {
        &self.rules.construction.resources
    }

    pub(crate) fn new(rules: &'a DecisionRules<'r>) -> Self {
        Self {
            rules,
            eligible_units: OnceCell::new(),
            eligible_projects: OnceCell::new(),
        }
    }

    fn meets_resource_requirement(
        &self,
        player: &Player,
        requirement: Option<&ResourceRequirement<'_>>,
    ) -> bool {
        match requirement {
            Some(ResourceRequirement::Installed(id)) => player
                .resources
                .get_installed(&self.resources().names, *id)
                .is_some_and(|amount| *amount > 0),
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

    pub(crate) fn eligible_buildings(&self, player: &Player) -> impl Iterator<Item = BuildingKind> {
        let construction = &self.rules.construction;
        let research = construction.research_completions(player);
        construction
            .buildings
            .iter()
            .enumerate()
            .filter(move |(_, (_, prerequisites))| {
                prerequisites.research.met(&research)
                    && self.meets_resource_requirement(player, prerequisites.resource.as_ref())
            })
            .map(|(i, _)| {
                self.rules
                    .building_names
                    .kind(BuildingTypeId::from_index(i))
            })
    }

    pub(crate) fn building_definition(&self, kind: &BuildingKind) -> Option<&'r BuildingDef> {
        let id = kind.id_for(&self.rules.building_names)?;
        self.rules
            .construction
            .buildings
            .get(id.index())
            .map(|(definition, _)| *definition)
    }

    pub(crate) fn district_definition(&self, kind: &DistrictKind) -> Option<&'r DistrictDef> {
        self.rules.districts.definition_for(kind)
    }

    pub(crate) fn districts(&self) -> impl Iterator<Item = (DistrictKind, &'r DistrictDef)> {
        self.rules.districts.iter()
    }

    pub(crate) fn wonder_definition(&self, kind: &WonderKind) -> Option<&'r WonderDef> {
        self.rules.wonders.definition_for(kind)
    }

    pub(crate) fn wonders(&self) -> impl Iterator<Item = (WonderKind, &'r WonderDef)> {
        self.rules.wonders.iter()
    }

    pub(crate) fn project_definition(&self, kind: &ProjectKind) -> Option<&'r ProjectDef> {
        self.rules.projects.definition_for(kind)
    }

    pub(crate) fn eligible_projects(
        &self,
        player: &Player,
    ) -> impl Iterator<Item = (ProjectKind, &'r ProjectDef)> {
        self.eligible_projects
            .get_or_init(|| {
                let research = self.rules.construction.research_completions(player);
                self.rules
                    .projects
                    .iter()
                    .filter(|(_, project)| {
                        project.prerequisites.research.met(&research)
                            && self.meets_resource_requirement(
                                player,
                                project.prerequisites.resource.as_ref(),
                            )
                    })
                    .map(|(id, _)| id)
                    .collect()
            })
            .iter()
            .map(|&id| {
                let project = self
                    .rules
                    .projects
                    .get(id)
                    .expect("eligible project in installed catalog");
                (self.rules.projects.kind(id), project.definition)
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
        let decision_rules = DecisionRules::new(
            &rules,
            UnitTypeNames::new(&rules),
            research.domains(),
            ResourceTypeNames::new(&rules),
            crate::rules::compiled_buildings::BuildingNames::new(&rules),
            crate::rules::compiled_projects::ProjectNames::new(&rules),
            &game.systems,
        );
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

        research.bind_membership(&mut game);
        let player = game.players.get_mut(actor).unwrap();
        let memberships = decision_rules.construction.research_completions(player);
        assert!(matches!(
            memberships.technologies,
            MembershipLookup::Bound(_)
        ));
        assert!(matches!(memberships.civics, MembershipLookup::Bound(_)));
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
        Compiled::new(&foreign, &game).bind_membership(&mut game);
        let player = game.players.get_mut(actor).unwrap();
        check(player, (false, false));
        player.technologies.insert("required_tech".into());
        check(player, (true, true));
    }
}
