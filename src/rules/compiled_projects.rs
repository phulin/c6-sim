//! Stock project identities and construction requirements.
use super::{
    ProjectDef, Ruleset,
    compiled_construction::{CompiledConstruction, Prerequisites},
    stock_kinds::{KindMap, stock_kind},
};
use crate::model::DistrictKind;

stock_kind!(
    /// A stock city project.
    ProjectKind, "project" {
        BreadAndCircuses = "bread_and_circuses",
        BreadAndCircusesCoastal = "bread_and_circuses_coastal",
        BuildNuclearDevice = "build_nuclear_device",
        BuildThermonuclearDevice = "build_thermonuclear_device",
        CampusResearchGrants = "campus_research_grants",
        CarbonRecapture = "carbon_recapture",
        Carnival = "carnival",
        CommercialHubInvestment = "commercial_hub_investment",
        ConvertToCoalPower = "convert_to_coal_power",
        ConvertToNuclearPower = "convert_to_nuclear_power",
        ConvertToOilPower = "convert_to_oil_power",
        CourtFestival = "court_festival",
        CreateProduct = "create_product",
        DecommissionCoalPowerPlant = "decommission_coal_power_plant",
        DecommissionNuclearPowerPlant = "decommission_nuclear_power_plant",
        DecommissionOilPowerPlant = "decommission_oil_power_plant",
        EncampmentTraining = "encampment_training",
        HarborShipping = "harbor_shipping",
        HolySitePrayers = "holy_site_prayers",
        IndustrialZoneLogistics = "industrial_zone_logistics",
        LagrangeLaserStation = "lagrange_laser_station",
        LaunchEarthSatellite = "launch_earth_satellite",
        LaunchExoplanetExpedition = "launch_exoplanet_expedition",
        LaunchMarsColony = "launch_mars_colony",
        LaunchMoonLanding = "launch_moon_landing",
        LijiaFaith = "lijia_faith",
        LijiaFood = "lijia_food",
        LijiaGold = "lijia_gold",
        ManhattanProject = "manhattan_project",
        MoveCapital = "move_capital",
        OperationIvy = "operation_ivy",
        RecommissionNuclearReactor = "recommission_nuclear_reactor",
        RepairOuterDefenses = "repair_outer_defenses",
        SendAid = "send_aid",
        TerrestrialLaserStation = "terrestrial_laser_station",
        TheaterSquareFestival = "theater_square_festival",
        TrainAstronauts = "train_astronauts",
        TrainAthletes = "train_athletes",
        WaterCarnival = "water_carnival",
    }
);

impl ProjectKind {
    pub(crate) fn is_nuclear(self) -> bool {
        matches!(
            self,
            Self::ManhattanProject
                | Self::OperationIvy
                | Self::BuildNuclearDevice
                | Self::BuildThermonuclearDevice
        )
    }

    pub(crate) fn is_space_launch(self) -> bool {
        matches!(
            self,
            Self::LaunchEarthSatellite
                | Self::LaunchMoonLanding
                | Self::LaunchMarsColony
                | Self::LaunchExoplanetExpedition
        )
    }
}

pub(crate) struct CompiledProjects<'r> {
    entries: KindMap<ProjectKind, ProjectType<'r>>,
}

pub(super) struct ProjectType<'r> {
    pub(super) definition: &'r ProjectDef,
    pub(super) prerequisites: Prerequisites<'r>,
    // The definition records whether an unresolved district was required.
    pub(super) required_district: Option<DistrictKind>,
}

impl<'r> CompiledProjects<'r> {
    pub(super) fn new(rules: &'r Ruleset, construction: &CompiledConstruction<'r>) -> Self {
        Self {
            entries: rules
                .projects
                .iter()
                .map(|(kind, definition)| {
                    (
                        kind,
                        ProjectType {
                            definition,
                            prerequisites: construction.compile(&definition.requirements),
                            required_district: definition
                                .district
                                .filter(|&district| rules.districts.contains_key(district)),
                        },
                    )
                })
                .collect(),
        }
    }

    pub(super) fn get(&self, kind: ProjectKind) -> Option<&ProjectType<'r>> {
        self.entries.get(kind)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (ProjectKind, &ProjectType<'r>)> {
        self.entries.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Production;

    #[test]
    fn project_kinds_keep_lexical_order_and_wire_keys() {
        let kinds = ProjectKind::ALL;
        assert!(
            kinds
                .windows(2)
                .all(|pair| pair[0].as_str() < pair[1].as_str())
        );
        assert!(
            kinds
                .iter()
                .all(|&kind| ProjectKind::from_key(kind.as_str()) == Some(kind))
        );
        let wire = r#"{"Project":"campus_research_grants"}"#;
        let item = Production::Project(ProjectKind::CampusResearchGrants);
        assert_eq!(serde_json::from_str::<Production>(wire).unwrap(), item);
        assert_eq!(serde_json::to_string(&item).unwrap(), wire);
        assert!(serde_json::from_str::<ProjectKind>(r#""custom_project""#).is_err());
    }
}
