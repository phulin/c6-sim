use super::stock_kinds::KindMap;
use super::{
    BuildingDef, DecisionRules, DistrictDef, ProjectDef, Requirements, Ruleset, UnitDef, WonderDef,
    compiled_resources::CompiledResources, compiled_units::UnitTypeId,
    compiled_wonders::WonderType,
};
use crate::{
    civilization::infrastructure::CompiledBuildingAdmission,
    feature_removal,
    ids::PlayerId,
    model::{
        BuildingKind, DistrictKind, Era, Feature, Player, ProjectKind, ResourceKind, UnitKind,
        WonderKind,
    },
    query::{self, construction::player::ConstructionCategory},
    research::membership::{CivicId, ResearchMembership, TechnologyId},
};
use std::{
    cell::OnceCell,
    collections::BTreeMap,
    sync::{Arc, OnceLock, RwLock},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ResearchPrerequisites {
    technology: Option<TechnologyId>,
    civic: Option<CivicId>,
}

impl ResearchPrerequisites {
    pub(super) fn met(&self, research: &ResearchCompletions<'_>) -> bool {
        self.met_with_alternate_technology(research, |_| false)
    }

    fn met_with_alternate_technology(
        &self,
        research: &ResearchCompletions<'_>,
        alternate: impl FnOnce(&TechnologyId) -> bool,
    ) -> bool {
        self.technology.as_ref().is_none_or(|requirement| {
            research.technologies.contains(requirement) || alternate(requirement)
        }) && self
            .civic
            .as_ref()
            .is_none_or(|requirement| research.civics.contains(requirement))
    }

    pub(super) fn any_completed(&self, research: &ResearchCompletions<'_>) -> bool {
        self.technology
            .as_ref()
            .is_some_and(|requirement| research.technologies.contains(requirement))
            || self.civic_completed(research)
    }

    fn civic_completed(&self, research: &ResearchCompletions<'_>) -> bool {
        self.civic
            .as_ref()
            .is_some_and(|requirement| research.civics.contains(requirement))
    }
}

pub(super) struct ResearchCompletions<'a> {
    technologies: &'a ResearchMembership<TechnologyId>,
    civics: &'a ResearchMembership<CivicId>,
}

pub(super) struct Prerequisites {
    research: ResearchPrerequisites,
    resource: Option<ResourceKind>,
}

impl Prerequisites {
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
    prerequisites: &'a Prerequisites,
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
                requirements.technology.as_ref().is_none_or(|key| {
                    player.technologies.contains(key)
                        || *key == TechnologyId::SteamPower
                            && early_canal()
                            && player.technologies.contains(&TechnologyId::Masonry)
                }) && requirements
                    .civic
                    .as_ref()
                    .is_none_or(|key| player.civics.contains(key))
                    && requirements
                        .resource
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
                        *requirement == TechnologyId::SteamPower
                            && early_canal()
                            && research.technologies.contains(&TechnologyId::Masonry)
                    })
                    && prerequisites
                        .resource
                        .is_none_or(|kind| query::has_resource(player, kind))
            }
        }
    }
}

pub(super) struct CompiledConstruction<'r> {
    resources: CompiledResources,
    buildings: KindMap<BuildingKind, (&'r BuildingDef, Prerequisites)>,
    category_luxuries: [bool; ConstructionCategory::ALL.len()],
    research_eligibility: RwLock<BTreeMap<PlayerId, Arc<ResearchEligibility>>>,
}

impl<'r> CompiledConstruction<'r> {
    pub(super) fn new(rules: &'r Ruleset) -> Self {
        let mut compiled = Self {
            resources: CompiledResources::new(rules),
            buildings: KindMap::new(),
            category_luxuries: ConstructionCategory::ALL
                .map(|category| category.needs_luxuries(rules)),
            research_eligibility: RwLock::new(BTreeMap::new()),
        };
        let buildings = rules
            .buildings
            .iter()
            .map(|(kind, def)| (kind, (def, compiled.compile(&def.requirements))))
            .collect();
        compiled.buildings = buildings;
        compiled
    }

    pub(super) fn compile(&self, requirements: &Requirements) -> Prerequisites {
        Prerequisites {
            research: self.compile_research(requirements.technology, requirements.civic),
            resource: requirements.resource,
        }
    }

    pub(super) fn compile_research(
        &self,
        technology: Option<TechnologyId>,
        civic: Option<CivicId>,
    ) -> ResearchPrerequisites {
        ResearchPrerequisites { technology, civic }
    }

    pub(super) fn research_completions<'a>(&self, player: &'a Player) -> ResearchCompletions<'a> {
        ResearchCompletions {
            technologies: &player.technologies,
            civics: &player.civics,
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
        prerequisites: &Prerequisites,
        player: &Player,
        research: &ResearchCompletions<'_>,
    ) -> bool {
        prerequisites.research.met(research)
            && prerequisites
                .resource
                .is_none_or(|kind| query::has_resource(player, kind))
    }
}

// Each session retains only the latest research projection for an actor.
struct ResearchEligibility {
    technologies: ResearchMembership<TechnologyId>,
    civics: ResearchMembership<CivicId>,
    units: OnceLock<Vec<UnitTypeId>>,
    buildings: OnceLock<Vec<BuildingKind>>,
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
    eligible_buildings: OnceCell<Vec<BuildingKind>>,
    eligible_projects: OnceCell<Vec<ProjectKind>>,
}

pub(crate) struct WonderConstruction<'a, 'r> {
    pub(crate) definition: &'r WonderDef,
    pub(crate) requirements: AcquisitionPrerequisites<'a, 'r>,
    pub(crate) era: Era,
}

impl<'a, 'r> ConstructionCatalog<'a, 'r> {
    pub(crate) fn improvements(&self) -> &'a super::compiled_improvements::CompiledImprovements {
        self.rules.improvements
    }

    pub(crate) fn resources(&self) -> &'a CompiledResources {
        &self.rules.construction.resources
    }

    pub(crate) fn feature_removal_researched(
        &self,
        feature: Feature,
        technologies: &ResearchMembership<TechnologyId>,
    ) -> bool {
        feature_removal::definition(feature)
            .is_none_or(|removal| technologies.contains(&removal.technology))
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
                    unit.resource
                        .is_none_or(|kind| query::has_resource(player, kind))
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
                        .filter(|(_, (_, prerequisites))| prerequisites.research.met(&research))
                        .map(|(kind, _)| kind)
                        .collect()
                });
                unlocks
                    .iter()
                    .copied()
                    .filter(|id| {
                        let (_, prerequisites) = &construction.buildings[*id];
                        prerequisites
                            .resource
                            .is_none_or(|kind| query::has_resource(player, kind))
                    })
                    .collect()
            })
            .iter()
            .map(|&kind| (kind, construction.buildings[kind].0))
    }

    fn installed_requirements<'b>(
        &'b self,
        prerequisites: &'b Prerequisites,
    ) -> AcquisitionPrerequisites<'b, 'r> {
        AcquisitionPrerequisites::Installed(InstalledPrerequisites {
            construction: &self.rules.construction,
            prerequisites,
        })
    }

    pub(crate) fn building_definition(&self, kind: BuildingKind) -> Option<&'r BuildingDef> {
        self.building_entry(kind).map(|(def, _)| def)
    }

    pub(crate) fn building_entry(
        &self,
        kind: BuildingKind,
    ) -> Option<(&'r BuildingDef, AcquisitionPrerequisites<'_, 'r>)> {
        let (def, requirements) = self.rules.construction.buildings.get(kind)?;
        Some((*def, self.installed_requirements(requirements)))
    }

    pub(crate) fn building_admission_entry(
        &self,
        kind: BuildingKind,
    ) -> Option<(
        &'r BuildingDef,
        AcquisitionPrerequisites<'_, 'r>,
        CompiledBuildingAdmission<'a>,
    )> {
        let (def, requirements) = self.building_entry(kind)?;
        Some((def, requirements, self.infrastructure().building(kind)))
    }

    pub(crate) fn district_definition(&self, kind: &DistrictKind) -> Option<&'r DistrictDef> {
        self.district_entry(kind).map(|(def, _)| def)
    }

    pub(crate) fn district_entry(
        &self,
        kind: &DistrictKind,
    ) -> Option<(&'r DistrictDef, AcquisitionPrerequisites<'_, 'r>)> {
        let (def, requirements) = self.rules.districts.entry_for(*kind)?;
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
        Some(self.rules.wonders.entry_for(*kind)?.definition)
    }

    pub(crate) fn wonder_entry(&self, kind: &WonderKind) -> Option<WonderConstruction<'_, 'r>> {
        Some(self.installed_wonder(self.rules.wonders.entry_for(*kind)?))
    }

    pub(crate) fn wonders(&self) -> impl Iterator<Item = (WonderKind, WonderConstruction<'_, 'r>)> {
        self.rules
            .wonders
            .iter()
            .map(|(kind, wonder)| (kind, self.installed_wonder(wonder)))
    }

    pub(crate) fn project_definition(&self, kind: ProjectKind) -> Option<&'r ProjectDef> {
        Some(self.rules.projects.get(kind)?.definition)
    }

    pub(crate) fn project_entry(
        &self,
        kind: ProjectKind,
    ) -> Option<(
        &'r ProjectDef,
        AcquisitionPrerequisites<'_, 'r>,
        Option<DistrictKind>,
    )> {
        let project = self.rules.projects.get(kind)?;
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
            .map(|&kind| {
                let project = self
                    .rules
                    .projects
                    .get(kind)
                    .expect("eligible project in installed catalog");
                (kind, project.definition)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{ResearchDef, compiled_units::UnitTypeNames};

    #[test]
    fn grouped_unit_research_preserves_dense_order_and_live_resources() {
        use crate::{civilization::ContentAccess, unit_economy};

        let mut rules = Ruleset::default();
        rules
            .technologies
            .insert(TechnologyId::Pottery.into(), ResearchDef::default());
        rules
            .technologies
            .insert(TechnologyId::Writing.into(), ResearchDef::default());
        rules
            .resources
            .insert(ResourceKind::Iron, Default::default());
        for index in 0..130 {
            rules.units.insert(
                format!("unit_{index:03}"),
                UnitDef {
                    requirements: Requirements {
                        technology: (index % 2 == 0).then_some(TechnologyId::Pottery),
                        civic: (index % 3 == 0).then_some(CivicId::CodeOfLaws),
                        resource: (index % 4 == 0).then_some(ResourceKind::Iron),
                    },
                    obsolete_technology: (index % 5 == 0).then_some(TechnologyId::Writing),
                    ..UnitDef::default()
                },
            );
        }
        let decision_rules = DecisionRules::new(&rules, UnitTypeNames::new(&rules));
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
                                .is_none_or(|key| query::has_resource(player, key))
                        },
                        || content.available(crate::civilization::ContentKind::Unit, key),
                    )
                })
                .map(|(key, _)| key.as_str())
                .collect();
            let actual: Vec<_> = ConstructionCatalog::new(&decision_rules)
                .for_actor(PlayerId(0))
                .eligible_units(player)
                .map(|(kind, _)| kind.as_str().to_owned())
                .collect();
            assert_eq!(actual, expected);
        };

        let mut player = Player::default();
        check(&player);
        player.technologies.insert(TechnologyId::Pottery);
        player.civics.insert(CivicId::CodeOfLaws);
        check(&player);
        player.resources.insert(ResourceKind::Iron, 1);
        check(&player);
        player.technologies.insert(TechnologyId::Writing);
        check(&player);
        player.resources.insert(ResourceKind::Iron, 0);
        check(&player);
    }
}
