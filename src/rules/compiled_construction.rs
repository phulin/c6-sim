use super::{
    BuildingDef, DecisionRules, DistrictDef, ProjectDef, Requirements, Ruleset, UnitDef, WonderDef,
    compiled_buildings::BuildingTypeId, compiled_projects::ProjectId,
    compiled_resources::CompiledResources, compiled_units::UnitTypeId,
};
use crate::{
    ids::Id,
    model::{BuildingKind, DistrictKind, Player, ProjectKind, UnitKind, WonderKind},
    query::{self, construction::player::ConstructionCategory},
    research::membership::{CivicId, Domain, Domains, MembershipLookup, TechnologyId},
    resources::{ResourceTypeId, ResourceTypeNames},
};
use std::{cell::OnceCell, sync::Arc};

pub(super) enum ResourceRequirement<'r> {
    Installed(ResourceTypeId),
    Named(&'r str),
}

#[derive(Clone, Copy, PartialEq, Eq)]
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ResearchPrerequisites<'r> {
    technology: Option<ResearchRequirement<'r, TechnologyId>>,
    civic: Option<ResearchRequirement<'r, CivicId>>,
}

impl ResearchPrerequisites<'_> {
    pub(super) fn met(&self, research: &ResearchCompletions<'_>) -> bool {
        self.technology
            .as_ref()
            .is_none_or(|requirement| requirement.completed(&research.technologies))
            && self
                .civic
                .as_ref()
                .is_none_or(|requirement| requirement.completed(&research.civics))
    }

    pub(super) fn any_completed(&self, research: &ResearchCompletions<'_>) -> bool {
        self.technology
            .as_ref()
            .is_some_and(|requirement| requirement.completed(&research.technologies))
            || self.civic_completed(research)
    }

    fn civic_completed(&self, research: &ResearchCompletions<'_>) -> bool {
        self.civic
            .as_ref()
            .is_some_and(|requirement| requirement.completed(&research.civics))
    }
}

pub(super) struct ResearchCompletions<'a> {
    technologies: MembershipLookup<'a, TechnologyId>,
    civics: MembershipLookup<'a, CivicId>,
}

pub(super) struct Prerequisites<'r> {
    research: ResearchPrerequisites<'r>,
    resource: Option<ResourceRequirement<'r>>,
}

impl Prerequisites<'_> {
    pub(super) fn required_civic_completed(&self, research: &ResearchCompletions<'_>) -> bool {
        self.research.civic_completed(research)
    }
}

pub(super) struct CompiledConstruction<'r> {
    research: Domains,
    resources: CompiledResources<'r>,
    buildings: Vec<(&'r BuildingDef, Prerequisites<'r>)>,
    category_luxuries: [bool; ConstructionCategory::ALL.len()],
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
            category_luxuries: ConstructionCategory::ALL
                .map(|category| category.needs_luxuries(rules)),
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
            resource: self.compile_resource(requirements.resource.as_deref()),
        }
    }

    pub(super) fn compile_resource(&self, key: Option<&'r str>) -> Option<ResourceRequirement<'r>> {
        key.map(|key| {
            self.resources.names.resolve(key).map_or(
                ResourceRequirement::Named(key),
                ResourceRequirement::Installed,
            )
        })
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

    pub(super) fn research_completions<'a>(&self, player: &'a Player) -> ResearchCompletions<'a> {
        ResearchCompletions {
            technologies: player.technologies.lookup(&self.research.technologies),
            civics: player.civics.lookup(&self.research.civics),
        }
    }

    pub(super) fn requirements_met(
        &self,
        prerequisites: &Prerequisites<'_>,
        player: &Player,
        research: &ResearchCompletions<'_>,
    ) -> bool {
        prerequisites.research.met(research)
            && self.meets_resource_requirement(player, prerequisites.resource.as_ref())
    }

    fn meets_resource_requirement(
        &self,
        player: &Player,
        requirement: Option<&ResourceRequirement<'_>>,
    ) -> bool {
        match requirement {
            Some(ResourceRequirement::Installed(id)) => player
                .resources
                .get_installed(&self.resources.names, *id)
                .is_some_and(|amount| *amount > 0),
            Some(ResourceRequirement::Named(key)) => query::has_resource(player, key),
            None => true,
        }
    }
}

/// Owner-wide construction facts shared by observations and action discovery
/// for one decision. The observed owner includes connected luxury availability.
pub(crate) struct ConstructionCatalog<'a, 'r> {
    rules: &'a DecisionRules<'r>,
    eligible_units: OnceCell<Vec<UnitTypeId>>,
    eligible_buildings: OnceCell<Vec<BuildingTypeId>>,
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
            eligible_buildings: OnceCell::new(),
            eligible_projects: OnceCell::new(),
        }
    }

    pub(crate) fn decision_rules(&self) -> &'a DecisionRules<'r> {
        self.rules
    }

    pub(crate) fn category_needs_luxuries(&self, category: ConstructionCategory) -> bool {
        self.rules.construction.category_luxuries[category as usize]
    }

    fn eligible_unit_ids(&self, player: &Player) -> &[UnitTypeId] {
        self.eligible_units.get_or_init(|| {
            let research = self.rules.construction.research_completions(player);
            self.rules
                .units
                .eligible_with_research(&research)
                .filter(|&id| {
                    let unit = self.rules.units.get(id).expect("installed unit");
                    self.rules
                        .construction
                        .meets_resource_requirement(player, unit.resource.as_ref())
                        && unit.available_to(id, player)
                })
                .collect()
        })
    }

    pub(crate) fn eligible_units(
        &self,
        player: &Player,
    ) -> impl Iterator<Item = (UnitKind, &'r UnitDef)> {
        self.eligible_unit_ids(player).iter().map(|&id| {
            let unit = self.rules.units.get(id).expect("eligible installed unit");
            (self.rules.units.kind(id), unit.definition)
        })
    }

    pub(crate) fn eligible_buildings(&self, player: &Player) -> impl Iterator<Item = BuildingKind> {
        self.eligible_building_definitions(player)
            .map(|(kind, _)| kind)
    }

    pub(crate) fn eligible_building_definitions(
        &self,
        player: &Player,
    ) -> impl Iterator<Item = (BuildingKind, &'r BuildingDef)> {
        let construction = &self.rules.construction;
        self.eligible_buildings
            .get_or_init(|| {
                let research = construction.research_completions(player);
                construction
                    .buildings
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, prerequisites))| {
                        construction.requirements_met(prerequisites, player, &research)
                    })
                    .map(|(index, _)| BuildingTypeId::from_index(index))
                    .collect()
            })
            .iter()
            .map(|&id| {
                (
                    self.rules.building_names.kind(id),
                    construction.buildings[id.index()].0,
                )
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
                        self.rules.construction.requirements_met(
                            &project.prerequisites,
                            player,
                            &research,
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
    fn grouped_unit_research_preserves_dense_order_and_live_resources() {
        use crate::{civilization::ContentAccess, unit_economy};

        let mut rules = Ruleset::default();
        rules
            .technologies
            .insert("unlock".into(), ResearchDef::default());
        rules
            .technologies
            .insert("obsolete".into(), ResearchDef::default());
        rules.resources.insert("iron".into(), Default::default());
        for index in 0..130 {
            rules.units.insert(
                format!("unit_{index:03}"),
                UnitDef {
                    requirements: Requirements {
                        technology: (index % 2 == 0).then(|| "unlock".into()),
                        civic: (index % 3 == 0).then(|| "named_civic".into()),
                        resource: (index % 4 == 0).then(|| "iron".into()),
                    },
                    obsolete_technology: (index % 5 == 0).then(|| "obsolete".into()),
                    ..UnitDef::default()
                },
            );
        }
        let domains = Domains::new(&rules);
        let resources = ResourceTypeNames::new(&rules);
        let decision_rules = DecisionRules::new(
            &rules,
            UnitTypeNames::new(&rules),
            domains,
            Arc::clone(&resources),
            crate::rules::compiled_buildings::BuildingNames::new(&rules),
            crate::rules::compiled_projects::ProjectNames::new(&rules),
            &Default::default(),
        );
        let check = |player: &Player| {
            let content = ContentAccess::new(&rules, player);
            let expected: Vec<_> = rules
                .units
                .iter()
                .filter(|(key, definition)| {
                    unit_economy::can_recruit_definition(
                        || unit_economy::unlocked(player, definition),
                        || unit_economy::hard_obsolete(player, definition),
                        || {
                            definition
                                .requirements
                                .resource
                                .as_deref()
                                .is_none_or(|key| query::has_resource(player, key))
                        },
                        || content.available(crate::civilization::ContentKind::Unit, key),
                    )
                })
                .map(|(key, _)| key.as_str())
                .collect();
            let actual: Vec<_> = ConstructionCatalog::new(&decision_rules)
                .eligible_units(player)
                .map(|(kind, _)| kind.as_str().to_owned())
                .collect();
            assert_eq!(actual, expected);
        };

        let mut player = Player::default();
        check(&player);
        player.technologies.insert("unlock".into());
        player.civics.insert("named_civic".into());
        check(&player);
        player.resources.bind(&resources);
        player.resources.insert("iron".into(), 1);
        check(&player);
        player.technologies.insert("obsolete".into());
        check(&player);
        player.resources.insert("iron".into(), 0);
        check(&player);
    }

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
