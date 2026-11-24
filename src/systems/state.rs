use crate::{
    ids::{CityId, PlayerId, PlotId},
    model::ImprovementOwnership,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SystemsState {
    #[serde(skip)]
    pub(crate) research_graphs: Option<std::sync::Arc<crate::research::StockGraphs>>,
    #[serde(skip)]
    pub(crate) building_names:
        Option<std::sync::Arc<crate::rules::compiled_buildings::BuildingNames>>,
    #[serde(skip)]
    pub(crate) district_types:
        Option<std::sync::Arc<crate::rules::compiled_districts::DistrictTypeNames>>,
    #[serde(skip)]
    pub(crate) improvement_types:
        Option<std::sync::Arc<crate::rules::compiled_improvements::ImprovementTypeNames>>,
    #[serde(skip)]
    pub(crate) wonder_types:
        Option<std::sync::Arc<crate::rules::compiled_wonders::WonderTypeNames>>,
    #[serde(skip)]
    pub(crate) government_names:
        Option<std::sync::Arc<crate::rules::compiled_governments::GovernmentNames>>,
    #[serde(skip)]
    pub(crate) project_names: Option<std::sync::Arc<crate::rules::compiled_projects::ProjectNames>>,
    #[serde(
        default,
        skip_serializing_if = "crate::visibility::intelligence::EntityKnowledge::is_empty"
    )]
    pub entity_knowledge: crate::visibility::intelligence::EntityKnowledge,
    pub district_pricing: crate::district_pricing::State,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) district_owner_slots: Option<BTreeMap<PlayerId, crate::model::DistrictOwnerSlots>>,
    #[serde(default)]
    pub bankruptcy: crate::bankruptcy::State,
    #[serde(default)]
    pub npc: crate::npc::State,
    #[serde(default)]
    pub unit_economy: crate::unit_economy::State,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub luxury_amenities: Option<crate::resources::LuxuryAmenitiesState>,
    #[serde(default)]
    pub ordinary_content: crate::ordinary_content::State,
    #[serde(default)]
    pub trade: crate::trade::State,
    #[serde(default)]
    pub geography: crate::geography::State,
    #[serde(default)]
    pub civilization: crate::civilization::traits::State,
    #[serde(default)]
    pub pending_captures: BTreeMap<CityId, PendingCapture>,
    pub research_boosts: crate::research_boosts::State,
    pub espionage: crate::espionage::State,
    pub congress: crate::congress::State,
    pub air: crate::air::State,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub improvement_ownership: BTreeMap<PlotId, ImprovementOwnership>,
    pub city_economy: crate::city_economy::State,
    pub tactics: crate::tactics::TacticsState,
    pub religion: crate::religion::State,
    pub culture: crate::culture::State,
    pub diplomacy: crate::diplomacy::State,
    pub environment: crate::environment::State,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingCapture {
    pub captor: PlayerId,
    pub previous_owner: PlayerId,
}
