use super::{
    BuildingDef, DecisionRules, DistrictDef, ProjectDef, Requirements, Ruleset, UnitDef, WonderDef,
    compiled_buildings::BuildingTypeId, compiled_districts::DistrictTypeId,
    compiled_projects::ProjectId, compiled_resources::CompiledResources,
    compiled_units::UnitTypeId, compiled_wonders::WonderType,
};
use crate::{
    civilization::infrastructure::CompiledBuildingAdmission,
    feature_removal,
    ids::{Id, PlayerId},
    model::{BuildingKind, DistrictKind, Era, Feature, Player, ProjectKind, UnitKind, WonderKind},
    query::{self, construction::player::ConstructionCategory},
    research::membership::{
        CivicId, Domain, Domains, MembershipLookup, ResearchMembership, TechnologyId,
    },
    resources::{ResourceTypeId, ResourceTypeNames},
};
use std::{
    cell::OnceCell,
    collections::BTreeMap,
    sync::{Arc, OnceLock, RwLock},
};

pub(super) enum ResourceRequirement<'r> {
    Installed(ResourceTypeId),
    Named(&'r str),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ResearchRequirement<'r, I> {
    Installed { id: I, key: &'r str },
    Named(&'r str),
}

impl<'r, I: Id> ResearchRequirement<'r, I> {
    pub(super) fn new(domain: &Domain<I>, key: &'r str) -> Self {
        domain
            .id(key)
            .map_or(Self::Named(key), |id| Self::Installed { id, key })
    }

    fn same_key(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Installed { id, .. }, Self::Installed { id: other, .. }) => id == other,
            (Self::Named(key), Self::Named(other)) => key == other,
            _ => false,
        }
    }

    pub(super) fn completed(&self, membership: &MembershipLookup<'_, I>) -> bool {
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
        self.met_with_alternate_technology(research, |_| false)
    }

    fn met_with_alternate_technology(
        &self,
        research: &ResearchCompletions<'_>,
        alternate: impl FnOnce(&ResearchRequirement<'_, TechnologyId>) -> bool,
    ) -> bool {
        self.technology.as_ref().is_none_or(|requirement| {
            requirement.completed(&research.technologies) || alternate(requirement)
        }) && self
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

pub(crate) enum AcquisitionPrerequisites<'a, 'r> {
    Named(&'r Requirements),
    Installed(InstalledPrerequisites<'a, 'r>),
}

pub(crate) struct InstalledPrerequisites<'a, 'r> {
    construction: &'a CompiledConstruction<'r>,
    prerequisites: &'a Prerequisites<'r>,
}

impl AcquisitionPrerequisites<'_, '_> {
    pub(crate) fn met(&self, player: &Player) -> bool {
        match self {
            Self::Named(requirements) => query::requirements_met(player, requirements),
            Self::Installed(InstalledPrerequisites {
                construction,
                prerequisites,
            }) => construction.requirements_met(
                prerequisites,
                player,
                &construction.research_completions(player),
            ),
        }
    }

    pub(crate) fn research_met(&self, player: &Player) -> bool {
        match self {
            Self::Named(requirements) => query::research_requirements_met(player, requirements),
            Self::Installed(InstalledPrerequisites {
                construction,
                prerequisites,
            }) => prerequisites
                .research
                .met(&construction.research_completions(player)),
        }
    }

    /// Mandate of Heaven adds Masonry as an alternate to a Canal's Steam Power gate.
    pub(crate) fn district_met(&self, player: &Player, early_canal: impl FnOnce() -> bool) -> bool {
        match self {
            Self::Named(requirements) => {
                requirements.technology.as_deref().is_none_or(|key| {
                    player.technologies.contains(key)
                        || key == "steam_power"
                            && early_canal()
                            && player.technologies.contains("masonry")
                }) && requirements
                    .civic
                    .as_deref()
                    .is_none_or(|key| player.civics.contains(key))
                    && requirements
                        .resource
                        .as_deref()
                        .is_none_or(|key| query::has_resource(player, key))
            }
            Self::Installed(InstalledPrerequisites {
                construction,
                prerequisites,
            }) => {
                let research = construction.research_completions(player);
                prerequisites
                    .research
                    .met_with_alternate_technology(&research, |requirement| {
                        requirement.same_key(&construction.steam_power)
                            && early_canal()
                            && construction.masonry.completed(&research.technologies)
                    })
                    && construction
                        .meets_resource_requirement(player, prerequisites.resource.as_ref())
            }
        }
    }
}

pub(super) struct CompiledConstruction<'r> {
    research: Domains,
    steam_power: ResearchRequirement<'static, TechnologyId>,
    masonry: ResearchRequirement<'static, TechnologyId>,
    resources: CompiledResources<'r>,
    feature_removal:
        [(Feature, ResearchRequirement<'static, TechnologyId>); feature_removal::DEFINITIONS.len()],
    buildings: Vec<(&'r BuildingDef, Prerequisites<'r>)>,
    category_luxuries: [bool; ConstructionCategory::ALL.len()],
    research_eligibility: RwLock<BTreeMap<PlayerId, Arc<ResearchEligibility>>>,
}

impl<'r> CompiledConstruction<'r> {
    pub(super) fn new(
        rules: &'r Ruleset,
        research: Domains,
        resource_names: Arc<ResourceTypeNames>,
    ) -> Self {
        let mut compiled = Self {
            steam_power: ResearchRequirement::new(&research.technologies, "steam_power"),
            masonry: ResearchRequirement::new(&research.technologies, "masonry"),
            resources: CompiledResources::new(rules, resource_names, &research.technologies),
            feature_removal: feature_removal::DEFINITIONS.map(|(feature, removal)| {
                (
                    feature,
                    ResearchRequirement::new(&research.technologies, removal.technology),
                )
            }),
            research,
            buildings: Vec::new(),
            category_luxuries: ConstructionCategory::ALL
                .map(|category| category.needs_luxuries(rules)),
            research_eligibility: RwLock::new(BTreeMap::new()),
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

    fn research_eligibility(&self, actor: PlayerId, player: &Player) -> Arc<ResearchEligibility> {
        if let Some(eligibility) = self
            .research_eligibility
            .read()
            .expect("construction research cache")
            .get(&actor)
            .filter(|eligibility| eligibility.matches(player))
        {
            return Arc::clone(eligibility);
        }
        let fresh = Arc::new(ResearchEligibility::new(player));
        self.research_eligibility
            .write()
            .expect("construction research cache")
            .insert(actor, Arc::clone(&fresh));
        fresh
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

    pub(super) fn meets_resource_requirement(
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

// Each session retains only the latest research projection for an actor.
struct ResearchEligibility {
    technologies: ResearchMembership<TechnologyId>,
    civics: ResearchMembership<CivicId>,
    units: OnceLock<Vec<UnitTypeId>>,
    buildings: OnceLock<Vec<BuildingTypeId>>,
}

impl ResearchEligibility {
    fn new(player: &Player) -> Self {
        Self {
            technologies: player.technologies.clone(),
            civics: player.civics.clone(),
            units: OnceLock::new(),
            buildings: OnceLock::new(),
        }
    }

    fn matches(&self, player: &Player) -> bool {
        self.technologies == player.technologies && self.civics == player.civics
    }
}

/// Owner-wide construction facts shared by observations and action discovery
/// for one decision. The observed owner includes connected luxury availability.
pub(crate) struct ConstructionCatalog<'a, 'r> {
    rules: &'a DecisionRules<'r>,
    actor: Option<PlayerId>,
    research_eligibility: OnceCell<Arc<ResearchEligibility>>,
    eligible_units: OnceCell<Vec<UnitTypeId>>,
    eligible_buildings: OnceCell<Vec<BuildingTypeId>>,
    eligible_projects: OnceCell<Vec<ProjectId>>,
}

pub(crate) struct WonderConstruction<'a, 'r> {
    pub(crate) definition: &'r WonderDef,
    pub(crate) requirements: AcquisitionPrerequisites<'a, 'r>,
    pub(crate) era: Era,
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

    pub(crate) fn technology_completions<'p>(
        &self,
        player: &'p Player,
    ) -> MembershipLookup<'p, TechnologyId> {
        player
            .technologies
            .lookup(&self.rules.construction.research.technologies)
    }

    pub(crate) fn feature_removal_researched(
        &self,
        feature: Feature,
        technologies: &MembershipLookup<'_, TechnologyId>,
    ) -> bool {
        self.rules
            .construction
            .feature_removal
            .iter()
            .find(|(kind, _)| *kind == feature)
            .is_none_or(|(_, requirement)| requirement.completed(technologies))
    }

    pub(crate) fn infrastructure(
        &self,
    ) -> &'a crate::civilization::infrastructure::CompiledInfrastructure {
        &self.rules.infrastructure
    }

    pub(crate) fn new(rules: &'a DecisionRules<'r>) -> Self {
        Self {
            rules,
            actor: None,
            research_eligibility: OnceCell::new(),
            eligible_units: OnceCell::new(),
            eligible_buildings: OnceCell::new(),
            eligible_projects: OnceCell::new(),
        }
    }

    pub(crate) fn for_actor(mut self, actor: PlayerId) -> Self {
        self.actor = Some(actor);
        self
    }

    fn research_eligibility(&self, player: &Player) -> &ResearchEligibility {
        self.research_eligibility.get_or_init(|| match self.actor {
            Some(actor) => self.rules.construction.research_eligibility(actor, player),
            None => Arc::new(ResearchEligibility::new(player)),
        })
    }

    pub(crate) fn unit_access<'p>(
        &self,
        player: &'p Player,
    ) -> super::compiled_units::CompiledUnitAccess<'a, 'r, 'p> {
        self.rules.units.access(player, &self.rules.construction)
    }

    pub(crate) fn decision_rules(&self) -> &'a DecisionRules<'r> {
        self.rules
    }

    pub(crate) fn category_needs_luxuries(&self, category: ConstructionCategory) -> bool {
        self.rules.construction.category_luxuries[category as usize]
    }

    fn eligible_unit_ids(&self, player: &Player) -> &[UnitTypeId] {
        self.eligible_units.get_or_init(|| {
            let unlocks = self.research_eligibility(player).units.get_or_init(|| {
                let research = self.rules.construction.research_completions(player);
                self.rules.units.eligible_with_research(&research).collect()
            });
            unlocks
                .iter()
                .copied()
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
                let unlocks = self.research_eligibility(player).buildings.get_or_init(|| {
                    let research = construction.research_completions(player);
                    construction
                        .buildings
                        .iter()
                        .enumerate()
                        .filter(|(_, (_, prerequisites))| prerequisites.research.met(&research))
                        .map(|(index, _)| BuildingTypeId::from_index(index))
                        .collect()
                });
                unlocks
                    .iter()
                    .copied()
                    .filter(|id| {
                        let (_, prerequisites) = &construction.buildings[id.index()];
                        construction
                            .meets_resource_requirement(player, prerequisites.resource.as_ref())
                    })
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

    fn installed_requirements<'b>(
        &'b self,
        prerequisites: &'b Prerequisites<'r>,
    ) -> AcquisitionPrerequisites<'b, 'r> {
        AcquisitionPrerequisites::Installed(InstalledPrerequisites {
            construction: &self.rules.construction,
            prerequisites,
        })
    }

    pub(crate) fn building_definition(&self, kind: &BuildingKind) -> Option<&'r BuildingDef> {
        self.building_entry(kind).map(|(def, _)| def)
    }

    pub(crate) fn building_entry(
        &self,
        kind: &BuildingKind,
    ) -> Option<(&'r BuildingDef, AcquisitionPrerequisites<'_, 'r>)> {
        let id = kind.id_for(&self.rules.building_names)?;
        self.building_entry_by_id(id)
    }

    fn building_entry_by_id(
        &self,
        id: BuildingTypeId,
    ) -> Option<(&'r BuildingDef, AcquisitionPrerequisites<'_, 'r>)> {
        let (def, requirements) = self.rules.construction.buildings.get(id.index())?;
        Some((*def, self.installed_requirements(requirements)))
    }

    pub(crate) fn building_admission_entry(
        &self,
        kind: &BuildingKind,
    ) -> Option<(
        &'r BuildingDef,
        AcquisitionPrerequisites<'_, 'r>,
        CompiledBuildingAdmission<'a>,
    )> {
        let id = kind.id_for(&self.rules.building_names)?;
        let (def, requirements) = self.building_entry_by_id(id)?;
        Some((def, requirements, self.infrastructure().building(id)))
    }

    pub(crate) fn district_definition(&self, kind: &DistrictKind) -> Option<&'r DistrictDef> {
        self.district_entry(kind).map(|(def, _)| def)
    }

    pub(crate) fn district_entry(
        &self,
        kind: &DistrictKind,
    ) -> Option<(&'r DistrictDef, AcquisitionPrerequisites<'_, 'r>)> {
        let (def, requirements) = self.rules.districts.entry_for(kind)?;
        Some((def, self.installed_requirements(requirements)))
    }

    pub(crate) fn districts(
        &self,
    ) -> impl Iterator<
        Item = (
            DistrictKind,
            &'r DistrictDef,
            AcquisitionPrerequisites<'_, 'r>,
        ),
    > {
        self.rules
            .districts
            .iter()
            .map(|(kind, def, requirements)| (kind, def, self.installed_requirements(requirements)))
    }

    fn installed_wonder<'b>(&'b self, wonder: &'b WonderType<'r>) -> WonderConstruction<'b, 'r> {
        WonderConstruction {
            definition: wonder.definition,
            requirements: self.installed_requirements(&wonder.requirements),
            era: wonder.era,
        }
    }

    pub(crate) fn wonder_definition(&self, kind: &WonderKind) -> Option<&'r WonderDef> {
        Some(self.rules.wonders.entry_for(kind)?.definition)
    }

    pub(crate) fn wonder_entry(&self, kind: &WonderKind) -> Option<WonderConstruction<'_, 'r>> {
        Some(self.installed_wonder(self.rules.wonders.entry_for(kind)?))
    }

    pub(crate) fn wonders(&self) -> impl Iterator<Item = (WonderKind, WonderConstruction<'_, 'r>)> {
        self.rules
            .wonders
            .iter()
            .map(|(kind, wonder)| (kind, self.installed_wonder(wonder)))
    }

    pub(crate) fn project_definition(&self, kind: &ProjectKind) -> Option<&'r ProjectDef> {
        self.rules.projects.definition_for(kind)
    }

    pub(crate) fn project_entry(
        &self,
        kind: &ProjectKind,
    ) -> Option<(
        &'r ProjectDef,
        AcquisitionPrerequisites<'_, 'r>,
        Option<DistrictTypeId>,
    )> {
        let project = self.rules.projects.entry_for(kind)?;
        Some((
            project.definition,
            self.installed_requirements(&project.prerequisites),
            project.required_district,
        ))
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
                .for_actor(PlayerId::from_index(0))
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
            let catalog = ConstructionCatalog::new(&decision_rules).for_actor(actor);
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
        player.civics.remove("required_civic");
        player.civics.insert("unrelated_civic".into());
        check(player, (false, false));
        player.civics.remove("unrelated_civic");
        player.civics.insert("required_civic".into());
        check(player, (true, true));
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
