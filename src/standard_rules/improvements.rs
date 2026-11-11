//! Public GS ordinary improvement base and research-dependent yield facts.
use crate::{
    model::{Player, Plot},
    rules::Ruleset,
    yields::Yields,
};

// Improvement ID, technology (or empty), civic (or empty), F/P/G/S/C/F yields.
type StageRow = (&'static str, &'static str, &'static str, [i32; 6]);
#[rustfmt::skip]
const STAGES: &[StageRow] = &[
    ("mine", "apprenticeship", "", [0,1,0,0,0,0]),
    ("mine", "industrialization", "", [0,1,0,0,0,0]),
    ("mine", "smart_materials", "", [0,1,0,0,0,0]),
    ("quarry", "gunpowder", "", [0,1,0,0,0,0]),
    ("quarry", "rocketry", "", [0,1,0,0,0,0]),
    ("quarry", "predictive_systems", "", [0,1,0,0,0,0]),
    ("pasture", "stirrups", "", [1,0,0,0,0,0]),
    ("pasture", "replaceable_parts", "", [0,1,0,0,0,0]),
    ("pasture", "robotics", "", [1,0,0,0,0,0]),
    ("camp", "", "mercantilism", [1,1,0,0,0,0]),
    ("camp", "synthetic_materials", "", [0,0,2,0,0,0]),
    ("plantation", "", "feudalism", [1,0,0,0,0,0]),
    ("plantation", "scientific_theory", "", [1,0,0,0,0,0]),
    ("plantation", "", "globalization", [0,0,2,0,0,0]),
    ("fishing_boats", "cartography", "", [0,0,2,0,0,0]),
    ("fishing_boats", "plastics", "", [1,0,0,0,0,0]),
    ("fishing_boats", "", "colonialism", [0,1,0,0,0,0]),
    ("lumber_mill", "steel", "", [0,1,0,0,0,0]),
    ("lumber_mill", "cybernetics", "", [0,1,0,0,0,0]),
    ("oil_well", "predictive_systems", "", [0,1,0,0,0,0]),
    ("offshore_oil_rig", "predictive_systems", "", [0,1,0,0,0,0]),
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
        .entry("ski_resort".into())
        .or_insert_with(|| crate::rules::ImprovementDef {
            name: "Ski Resort".into(),
            tourism: 400,
            amenities: 1,
            valid_terrains: vec![crate::model::Terrain::Mountain],
            requirements: crate::rules::Requirements {
                civic: Some("professional_sports".into()),
                ..Default::default()
            },
            work_target: crate::rules::WorkTarget::AdjacentOrUnderUnit,
            disallow_adjacent_same_kind: true,
            can_pillage: false,
            can_remove: false,
            workable: false,
            ..Default::default()
        });
    for (id, tech) in [
        ("fort", "siege_tactics"),
        ("airstrip", "flight"),
        ("missile_silo", "rocketry"),
        ("mountain_tunnel", "chemistry"),
    ] {
        rules
            .improvements
            .entry(id.into())
            .or_insert_with(|| crate::rules::ImprovementDef {
                automatic_fortification: id == "fort",
                forbidden_features: Vec::new(),
                work_target: Default::default(),
                disallow_adjacent_same_kind: false,
                can_pillage: true,
                can_remove: true,
                workable: true,
                name: id.replace('_', " "),
                requirements: crate::rules::Requirements {
                    technology: Some(tech.into()),
                    ..Default::default()
                },
                valid_terrains: if id == "mountain_tunnel" {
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
        "seastead".into(),
        crate::rules::ImprovementDef {
            name: "Seastead".into(),
            yields: yields([2, 0, 0, 0, 0, 0]),
            housing_hundredths: 200,
            valid_terrains: vec![crate::model::Terrain::Coast, crate::model::Terrain::Ocean],
            requirements: crate::rules::Requirements {
                technology: Some("seasteads".into()),
                ..Default::default()
            },
            disallow_adjacent_same_kind: true,
            forbidden_features: vec![crate::model::Feature::Reef],
            adjacency_effects: vec![
                crate::rules::ImprovementAdjacencyEffect {
                    source: crate::rules::ImprovementAdjacencySource::Improvement(
                        "fishing_boats".into(),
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
    if let Some(boats) = rules.improvements.get_mut("fishing_boats") {
        boats
            .adjacency_effects
            .push(crate::rules::ImprovementAdjacencyEffect {
                source: crate::rules::ImprovementAdjacencySource::Improvement("seastead".into()),
                yields: yields([0, 1, 0, 0, 0, 0]),
                tourism: 0,
            });
    }

    // Fractional improvement housing/placement and adjacency are separate from
    // these base yield/gate facts. Preserve existing simulator fields for those.
    for (id, base, tech) in [
        ("farm", [1, 0, 0, 0, 0, 0], ""),
        ("mine", [0, 1, 0, 0, 0, 0], "mining"),
        ("quarry", [0, 1, 0, 0, 0, 0], "mining"),
        ("pasture", [0, 1, 0, 0, 0, 0], "animal_husbandry"),
        ("camp", [0, 0, 2, 0, 0, 0], "animal_husbandry"),
        ("plantation", [0, 0, 2, 0, 0, 0], "irrigation"),
        ("fishing_boats", [1, 0, 0, 0, 0, 0], "sailing"),
        ("lumber_mill", [0, 2, 0, 0, 0, 0], "construction"),
        ("oil_well", [0, 2, 0, 0, 0, 0], "refining"),
        ("offshore_oil_rig", [0, 2, 0, 0, 0, 0], "plastics"),
        ("solar_farm", [0, 1, 1, 0, 0, 0], "satellites"),
    ] {
        if let Some(improvement) = rules.improvements.get_mut(id) {
            improvement.yields = yields(base);
            improvement.requirements.technology = (!tech.is_empty()).then(|| tech.into());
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
    if improvement.pillaged || plot.pillaged {
        return Yields::ZERO;
    }
    STAGES
        .iter()
        .filter(|(id, tech, civic, _)| {
            improvement.kind == *id
                && (tech.is_empty() || player.technologies.contains(*tech))
                && (civic.is_empty() || player.civics.contains(*civic))
        })
        .fold(Yields::ZERO, |mut result, (_, _, _, value)| {
            result += yields(*value);
            result
        })
}
