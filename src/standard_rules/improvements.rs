//! Public GS ordinary improvement base and research-dependent yield facts.
use crate::model::ImprovementKind;
use crate::research::membership::{CivicId, TechnologyId};
use crate::{
    model::{Player, Plot},
    rules::Ruleset,
    yields::Yields,
};

// Improvement ID, technology (or empty), civic (or empty), F/P/G/S/C/F yields.
type StageRow = (
    ImprovementKind,
    Option<TechnologyId>,
    Option<CivicId>,
    [i32; 6],
);
#[rustfmt::skip]
const STAGES: &[StageRow] = &[
    (ImprovementKind::Mine, Some(TechnologyId::Apprenticeship), None, [0,1,0,0,0,0]),
    (ImprovementKind::Mine, Some(TechnologyId::Industrialization), None, [0,1,0,0,0,0]),
    (ImprovementKind::Mine, Some(TechnologyId::SmartMaterials), None, [0,1,0,0,0,0]),
    (ImprovementKind::Quarry, Some(TechnologyId::Gunpowder), None, [0,1,0,0,0,0]),
    (ImprovementKind::Quarry, Some(TechnologyId::Rocketry), None, [0,1,0,0,0,0]),
    (ImprovementKind::Quarry, Some(TechnologyId::PredictiveSystems), None, [0,1,0,0,0,0]),
    (ImprovementKind::Pasture, Some(TechnologyId::Stirrups), None, [1,0,0,0,0,0]),
    (ImprovementKind::Pasture, Some(TechnologyId::ReplaceableParts), None, [0,1,0,0,0,0]),
    (ImprovementKind::Pasture, Some(TechnologyId::Robotics), None, [1,0,0,0,0,0]),
    (ImprovementKind::Camp, None, Some(CivicId::Mercantilism), [1,1,0,0,0,0]),
    (ImprovementKind::Camp, Some(TechnologyId::SyntheticMaterials), None, [0,0,2,0,0,0]),
    (ImprovementKind::Plantation, None, Some(CivicId::Feudalism), [1,0,0,0,0,0]),
    (ImprovementKind::Plantation, Some(TechnologyId::ScientificTheory), None, [1,0,0,0,0,0]),
    (ImprovementKind::Plantation, None, Some(CivicId::Globalization), [0,0,2,0,0,0]),
    (ImprovementKind::FishingBoats, Some(TechnologyId::Cartography), None, [0,0,2,0,0,0]),
    (ImprovementKind::FishingBoats, Some(TechnologyId::Plastics), None, [1,0,0,0,0,0]),
    (ImprovementKind::FishingBoats, None, Some(CivicId::Colonialism), [0,1,0,0,0,0]),
    (ImprovementKind::LumberMill, Some(TechnologyId::Steel), None, [0,1,0,0,0,0]),
    (ImprovementKind::LumberMill, Some(TechnologyId::Cybernetics), None, [0,1,0,0,0,0]),
    (ImprovementKind::OilWell, Some(TechnologyId::PredictiveSystems), None, [0,1,0,0,0,0]),
    (ImprovementKind::OffshoreOilRig, Some(TechnologyId::PredictiveSystems), None, [0,1,0,0,0,0]),
];

fn yields(y: [i32; 6]) -> Yields {
    Yields {
        food: y[0] * 100,
        production: y[1] * 100,
        gold: y[2] * 100,
        science: y[3] * 100,
        culture: y[4] * 100,
        faith: y[5] * 100,
    }
}

pub(super) fn install(rules: &mut Ruleset) {
    rules
        .improvements
        .get_or_insert_with(ImprovementKind::SkiResort, || {
            crate::rules::ImprovementDef {
                name: "Ski Resort".into(),
                tourism: 400,
                amenities: 1,
                valid_terrains: vec![crate::model::Terrain::Mountain],
                requirements: crate::rules::Requirements {
                    civic: Some(CivicId::ProfessionalSports),
                    ..Default::default()
                },
                work_target: crate::rules::WorkTarget::AdjacentOrUnderUnit,
                disallow_adjacent_same_kind: true,
                can_pillage: false,
                can_remove: false,
                workable: false,
                ..Default::default()
            }
        });
    for (id, tech) in [
        (ImprovementKind::Fort, TechnologyId::SiegeTactics),
        (ImprovementKind::Airstrip, TechnologyId::Flight),
        (ImprovementKind::MissileSilo, TechnologyId::Rocketry),
        (ImprovementKind::MountainTunnel, TechnologyId::Chemistry),
    ] {
        rules
            .improvements
            .get_or_insert_with(id, || crate::rules::ImprovementDef {
                automatic_fortification: id == ImprovementKind::Fort,
                forbidden_features: Vec::new(),
                work_target: Default::default(),
                disallow_adjacent_same_kind: false,
                can_pillage: true,
                can_remove: true,
                workable: true,
                name: id.as_str().replace('_', " "),
                requirements: crate::rules::Requirements {
                    technology: Some(tech),
                    ..Default::default()
                },
                valid_terrains: if id == ImprovementKind::MountainTunnel {
                    vec![crate::model::Terrain::Mountain]
                } else {
                    vec![
                        crate::model::Terrain::Grassland,
                        crate::model::Terrain::Plains,
                        crate::model::Terrain::Desert,
                        crate::model::Terrain::Tundra,
                        crate::model::Terrain::Snow,
                    ]
                },
                ..Default::default()
            });
    }

    rules.improvements.insert(
        ImprovementKind::Seastead,
        crate::rules::ImprovementDef {
            name: "Seastead".into(),
            yields: yields([2, 0, 0, 0, 0, 0]),
            housing_hundredths: 200,
            valid_terrains: vec![crate::model::Terrain::Coast, crate::model::Terrain::Ocean],
            requirements: crate::rules::Requirements {
                technology: Some(TechnologyId::Seasteads),
                ..Default::default()
            },
            disallow_adjacent_same_kind: true,
            forbidden_features: vec![crate::model::Feature::Reef],
            adjacency_effects: vec![
                crate::rules::ImprovementAdjacencyEffect {
                    source: crate::rules::ImprovementAdjacencySource::Improvement(
                        ImprovementKind::FishingBoats,
                    ),
                    yields: yields([0, 1, 0, 0, 0, 0]),
                    tourism: 0,
                },
                crate::rules::ImprovementAdjacencyEffect {
                    source: crate::rules::ImprovementAdjacencySource::Feature(
                        crate::model::Feature::Reef,
                    ),
                    yields: yields([0, 0, 0, 0, 1, 0]),
                    tourism: 100,
                },
            ],
            ..Default::default()
        },
    );
    if let Some(boats) = rules.improvements.get_mut(ImprovementKind::FishingBoats) {
        boats
            .adjacency_effects
            .push(crate::rules::ImprovementAdjacencyEffect {
                source: crate::rules::ImprovementAdjacencySource::Improvement(
                    ImprovementKind::Seastead,
                ),
                yields: yields([0, 1, 0, 0, 0, 0]),
                tourism: 0,
            });
    }

    // Fractional improvement housing/placement and adjacency are separate from
    // these base yield/gate facts. Preserve existing simulator fields for those.
    for (id, base, tech) in [
        (ImprovementKind::Farm, [1, 0, 0, 0, 0, 0], None),
        (
            ImprovementKind::Mine,
            [0, 1, 0, 0, 0, 0],
            Some(TechnologyId::Mining),
        ),
        (
            ImprovementKind::Quarry,
            [0, 1, 0, 0, 0, 0],
            Some(TechnologyId::Mining),
        ),
        (
            ImprovementKind::Pasture,
            [0, 1, 0, 0, 0, 0],
            Some(TechnologyId::AnimalHusbandry),
        ),
        (
            ImprovementKind::Camp,
            [0, 0, 2, 0, 0, 0],
            Some(TechnologyId::AnimalHusbandry),
        ),
        (
            ImprovementKind::Plantation,
            [0, 0, 2, 0, 0, 0],
            Some(TechnologyId::Irrigation),
        ),
        (
            ImprovementKind::FishingBoats,
            [1, 0, 0, 0, 0, 0],
            Some(TechnologyId::Sailing),
        ),
        (
            ImprovementKind::LumberMill,
            [0, 2, 0, 0, 0, 0],
            Some(TechnologyId::Construction),
        ),
        (
            ImprovementKind::OilWell,
            [0, 2, 0, 0, 0, 0],
            Some(TechnologyId::Refining),
        ),
        (
            ImprovementKind::OffshoreOilRig,
            [0, 2, 0, 0, 0, 0],
            Some(TechnologyId::Plastics),
        ),
        (
            ImprovementKind::SolarFarm,
            [0, 1, 1, 0, 0, 0],
            Some(TechnologyId::Satellites),
        ),
    ] {
        if let Some(improvement) = rules.improvements.get_mut(id) {
            improvement.yields = yields(base);
            improvement.requirements.technology = tech;
        }
    }
}

/// Add ordinary research-dependent yields for an owned, unpillaged improvement.
/// Unique improvements retain their own explicit rules instead of inheriting an
/// ordinary upgrade solely because their simulator definition was cloned.
pub fn yield_bonus(player: &Player, plot: &Plot) -> Yields {
    let Some(improvement) = &plot.improvement else {
        return Yields::ZERO;
    };
    if improvement.pillaged {
        return Yields::ZERO;
    }
    STAGES
        .iter()
        .filter(|(id, tech, civic, _)| {
            improvement.kind == *id
                && tech
                    .as_ref()
                    .is_none_or(|id| player.technologies.contains(id))
                && civic.as_ref().is_none_or(|id| player.civics.contains(id))
        })
        .fold(Yields::ZERO, |mut result, (_, _, _, value)| {
            result += yields(*value);
            result
        })
}
