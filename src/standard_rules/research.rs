//! Stock Technology and Civics Tree definitions. See `docs/research.md`.
use crate::{
    model::Era,
    rules::{ResearchCompletionReward, ResearchDef, Ruleset},
};
pub(crate) type Row = (
    &'static str,
    &'static str,
    Era,
    i32,
    &'static [&'static str],
);

pub(crate) fn stock_tree_rows(kind: crate::research::ResearchKind) -> &'static [Row] {
    use crate::research::ResearchKind::{Civic, Technology};
    match kind {
        Technology => TECHNOLOGIES,
        Civic => CIVICS,
    }
}
#[rustfmt::skip]
const TECHNOLOGIES: &[Row] = &[
    ("animal_husbandry", "Animal Husbandry", Era::Ancient, 25, &[]),
    ("archery", "Archery", Era::Ancient, 50, &["animal_husbandry"]),
    ("astrology", "Astrology", Era::Ancient, 50, &[]),
    ("bronze_working", "Bronze Working", Era::Ancient, 80, &["mining"]),
    ("irrigation", "Irrigation", Era::Ancient, 50, &["pottery"]),
    ("masonry", "Masonry", Era::Ancient, 80, &["mining"]),
    ("mining", "Mining", Era::Ancient, 25, &[]),
    ("pottery", "Pottery", Era::Ancient, 25, &[]),
    ("sailing", "Sailing", Era::Ancient, 50, &[]),
    ("wheel", "Wheel", Era::Ancient, 80, &["mining"]),
    ("writing", "Writing", Era::Ancient, 50, &["pottery"]),
    ("celestial_navigation", "Celestial Navigation", Era::Classical, 120, &["sailing", "astrology"]),
    ("construction", "Construction", Era::Classical, 200, &["masonry", "horseback_riding"]),
    ("currency", "Currency", Era::Classical, 120, &["writing"]),
    ("engineering", "Engineering", Era::Classical, 200, &["wheel"]),
    ("horseback_riding", "Horseback Riding", Era::Classical, 120, &["archery"]),
    ("iron_working", "Iron Working", Era::Classical, 120, &["bronze_working"]),
    ("mathematics", "Mathematics", Era::Classical, 200, &["currency"]),
    ("shipbuilding", "Shipbuilding", Era::Classical, 200, &["sailing"]),
    ("apprenticeship", "Apprenticeship", Era::Medieval, 300, &["currency", "horseback_riding"]),
    ("buttress", "Buttress", Era::Medieval, 300, &["shipbuilding", "mathematics"]),
    ("castles", "Castles", Era::Medieval, 390, &["construction"]),
    ("education", "Education", Era::Medieval, 390, &["mathematics", "apprenticeship"]),
    ("machinery", "Machinery", Era::Medieval, 300, &["iron_working", "engineering"]),
    ("military_engineering", "Military Engineering", Era::Medieval, 390, &["construction"]),
    ("military_tactics", "Military Tactics", Era::Medieval, 300, &["mathematics"]),
    ("stirrups", "Stirrups", Era::Medieval, 390, &["horseback_riding", "apprenticeship"]),
    ("astronomy", "Astronomy", Era::Renaissance, 730, &["education"]),
    ("banking", "Banking", Era::Renaissance, 600, &["education", "stirrups"]),
    ("cartography", "Cartography", Era::Renaissance, 600, &["buttress"]),
    ("gunpowder", "Gunpowder", Era::Renaissance, 600, &["apprenticeship", "stirrups", "military_engineering"]),
    ("mass_production", "Mass Production", Era::Renaissance, 600, &["education", "buttress", "military_tactics"]),
    ("metal_casting", "Metal Casting", Era::Renaissance, 730, &["gunpowder"]),
    ("printing", "Printing", Era::Renaissance, 600, &["machinery"]),
    ("siege_tactics", "Siege Tactics", Era::Renaissance, 730, &["castles"]),
    ("square_rigging", "Square Rigging", Era::Renaissance, 730, &["cartography"]),
    ("ballistics", "Ballistics", Era::Industrial, 930, &["metal_casting"]),
    ("economics", "Economics", Era::Industrial, 1070, &["scientific_theory", "metal_casting"]),
    ("industrialization", "Industrialization", Era::Industrial, 930, &["square_rigging", "mass_production"]),
    ("military_science", "Military Science", Era::Industrial, 930, &["siege_tactics", "printing"]),
    ("rifling", "Rifling", Era::Industrial, 1070, &["ballistics", "military_science"]),
    ("sanitation", "Sanitation", Era::Industrial, 1070, &["scientific_theory"]),
    ("scientific_theory", "Scientific Theory", Era::Industrial, 930, &["astronomy", "banking"]),
    ("steam_power", "Steam Power", Era::Industrial, 1070, &["industrialization"]),
    ("chemistry", "Chemistry", Era::Modern, 1370, &["sanitation", "replaceable_parts"]),
    ("combustion", "Combustion", Era::Modern, 1370, &["steel", "refining"]),
    ("electricity", "Electricity", Era::Modern, 1370, &["steam_power"]),
    ("flight", "Flight", Era::Modern, 1250, &["industrialization", "scientific_theory"]),
    ("radio", "Radio", Era::Modern, 1370, &["steam_power", "flight"]),
    ("refining", "Refining", Era::Modern, 1250, &["rifling"]),
    ("replaceable_parts", "Replaceable Parts", Era::Modern, 1250, &["economics"]),
    ("steel", "Steel", Era::Modern, 1250, &["rifling"]),
    ("advanced_ballistics", "Advanced Ballistics", Era::Atomic, 1480, &["replaceable_parts", "steel"]),
    ("advanced_flight", "Advanced Flight", Era::Atomic, 1480, &["radio"]),
    ("combined_arms", "Combined Arms", Era::Atomic, 1480, &["steel", "combustion"]),
    ("computers", "Computers", Era::Atomic, 1660, &["electricity", "radio"]),
    ("nuclear_fission", "Nuclear Fission", Era::Atomic, 1660, &["advanced_ballistics", "combined_arms"]),
    ("plastics", "Plastics", Era::Atomic, 1480, &["combustion"]),
    ("rocketry", "Rocketry", Era::Atomic, 1480, &["radio", "chemistry"]),
    ("synthetic_materials", "Synthetic Materials", Era::Atomic, 1660, &["plastics"]),
    ("composites", "Composites", Era::Information, 1850, &["synthetic_materials"]),
    ("guidance_systems", "Guidance Systems", Era::Information, 1850, &["rocketry", "advanced_ballistics"]),
    ("lasers", "Lasers", Era::Information, 1850, &["nuclear_fission"]),
    ("nanotechnology", "Nanotechnology", Era::Information, 2155, &["composites"]),
    ("nuclear_fusion", "Nuclear Fusion", Era::Information, 2155, &["lasers"]),
    ("robotics", "Robotics", Era::Information, 2155, &["computers", "satellites", "guidance_systems", "lasers"]),
    ("satellites", "Satellites", Era::Information, 1850, &["advanced_flight", "rocketry"]),
    ("stealth_technology", "Stealth Technology", Era::Information, 1850, &["synthetic_materials"]),
    ("telecommunications", "Telecommunications", Era::Information, 1850, &["computers"]),
    ("advanced_ai", "Advanced AI", Era::Future, 2200, &[]),
    ("advanced_power_cells", "Advanced Power Cells", Era::Future, 2200, &[]),
    ("cybernetics", "Cybernetics", Era::Future, 2200, &[]),
    ("future_tech", "Future Tech", Era::Future, 2600, &[]),
    ("offworld_mission", "Offworld Mission", Era::Future, 2500, &[]),
    ("predictive_systems", "Predictive Systems", Era::Future, 2200, &[]),
    ("seasteads", "Seasteads", Era::Future, 2200, &[]),
    ("smart_materials", "Smart Materials", Era::Future, 2200, &[]),
];
#[rustfmt::skip]
const CIVICS: &[Row] = &[
    ("code_of_laws", "Code of Laws", Era::Ancient, 20, &[]),
    ("craftsmanship", "Craftsmanship", Era::Ancient, 40, &["code_of_laws"]),
    ("early_empire", "Early Empire", Era::Ancient, 70, &["foreign_trade"]),
    ("foreign_trade", "Foreign Trade", Era::Ancient, 40, &["code_of_laws"]),
    ("military_tradition", "Military Tradition", Era::Ancient, 50, &["craftsmanship"]),
    ("mysticism", "Mysticism", Era::Ancient, 50, &["foreign_trade"]),
    ("state_workforce", "State Workforce", Era::Ancient, 70, &["craftsmanship"]),
    ("defensive_tactics", "Defensive Tactics", Era::Classical, 175, &["games_and_recreation", "political_philosophy"]),
    ("drama_and_poetry", "Drama and Poetry", Era::Classical, 110, &["early_empire"]),
    ("games_and_recreation", "Games and Recreation", Era::Classical, 110, &["state_workforce"]),
    ("military_training", "Military Training", Era::Classical, 120, &["military_tradition", "games_and_recreation"]),
    ("political_philosophy", "Political Philosophy", Era::Classical, 110, &["state_workforce", "early_empire"]),
    ("recorded_history", "Recorded History", Era::Classical, 175, &["political_philosophy", "drama_and_poetry"]),
    ("theology", "Theology", Era::Classical, 120, &["drama_and_poetry", "mysticism"]),
    ("civil_service", "Civil Service", Era::Medieval, 300, &["defensive_tactics", "recorded_history"]),
    ("divine_right", "Divine Right", Era::Medieval, 340, &["civil_service", "theology"]),
    ("feudalism", "Feudalism", Era::Medieval, 300, &["defensive_tactics"]),
    ("guilds", "Guilds", Era::Medieval, 420, &["feudalism", "civil_service"]),
    ("medieval_faires", "Medieval Faires", Era::Medieval, 420, &["feudalism"]),
    ("mercenaries", "Mercenaries", Era::Medieval, 340, &["military_training", "feudalism"]),
    ("naval_tradition", "Naval Tradition", Era::Medieval, 220, &["defensive_tactics"]),
    ("diplomatic_service", "Diplomatic Service", Era::Renaissance, 600, &["guilds"]),
    ("exploration", "Exploration", Era::Renaissance, 440, &["mercenaries", "medieval_faires"]),
    ("humanism", "Humanism", Era::Renaissance, 600, &["medieval_faires", "guilds"]),
    ("mercantilism", "Mercantilism", Era::Renaissance, 720, &["humanism"]),
    ("reformed_church", "Reformed Church", Era::Renaissance, 440, &["guilds", "divine_right"]),
    ("enlightenment", "The Enlightenment", Era::Renaissance, 720, &["humanism", "diplomatic_service"]),
    ("civil_engineering", "Civil Engineering", Era::Industrial, 1010, &["mercantilism"]),
    ("colonialism", "Colonialism", Era::Industrial, 800, &["mercantilism"]),
    ("nationalism", "Nationalism", Era::Industrial, 1010, &["enlightenment"]),
    ("natural_history", "Natural History", Era::Industrial, 1050, &["colonialism"]),
    ("opera_and_ballet", "Opera and Ballet", Era::Industrial, 800, &["enlightenment"]),
    ("scorched_earth", "Scorched Earth", Era::Industrial, 1210, &["nationalism"]),
    ("urbanization", "Urbanization", Era::Industrial, 1210, &["civil_engineering", "nationalism"]),
    ("capitalism", "Capitalism", Era::Modern, 1580, &["mass_media"]),
    ("communism", "Class Struggle", Era::Modern, 1640, &["ideology"]),
    ("conservation", "Conservation", Era::Modern, 1540, &["natural_history"]),
    ("ideology", "Ideology", Era::Modern, 1640, &["mass_media", "mobilization"]),
    ("mass_media", "Mass Media", Era::Modern, 1540, &["natural_history", "urbanization"]),
    ("mobilization", "Mobilization", Era::Modern, 1540, &["urbanization", "scorched_earth"]),
    ("nuclear_program", "Nuclear Program", Era::Modern, 1715, &["ideology"]),
    ("democracy", "Suffrage", Era::Modern, 1640, &["ideology"]),
    ("fascism", "Totalitarianism", Era::Modern, 1640, &["ideology"]),
    ("cold_war", "Cold War", Era::Atomic, 2185, &["ideology"]),
    ("cultural_heritage", "Cultural Heritage", Era::Atomic, 1955, &["conservation"]),
    ("professional_sports", "Professional Sports", Era::Atomic, 2185, &["ideology"]),
    ("rapid_deployment", "Rapid Deployment", Era::Atomic, 2415, &["cold_war"]),
    ("space_race", "Space Race", Era::Atomic, 2415, &["cold_war"]),
    ("digital_democracy", "Distributed Sovereignty", Era::Information, 3000, &["globalization", "social_media"]),
    ("environmentalism", "Environmentalism", Era::Information, 2880, &["cultural_heritage", "rapid_deployment"]),
    ("globalization", "Globalization", Era::Information, 2880, &["rapid_deployment", "space_race"]),
    ("near_future_governance", "Near Future Governance", Era::Information, 3100, &["environmentalism", "globalization"]),
    ("synthetic_technocracy", "Optimization Imperative", Era::Information, 3000, &["globalization", "social_media"]),
    ("social_media", "Social Media", Era::Information, 2880, &["space_race", "professional_sports"]),
    ("corporate_libertarianism", "Venture Politics", Era::Information, 3000, &["globalization", "social_media"]),
    ("cultural_hegemony", "Cultural Hegemony", Era::Future, 3200, &[]),
    ("exodus_imperative", "Exodus Imperative", Era::Future, 3200, &[]),
    ("future_civic", "Future Civic", Era::Future, 3500, &[]),
    ("global_warming_mitigation", "Global Warming Mitigation", Era::Future, 3200, &[]),
    ("information_warfare", "Information Warfare", Era::Future, 3200, &[]),
    ("smart_power_doctrine", "Smart Power Doctrine", Era::Future, 3200, &[]),
];
pub(super) fn install(rules: &mut Ruleset) {
    use crate::research::layout::{Config, RandomCostNode, TrackConfig};
    let keys = |items: &[&str]| items.iter().map(|k| (*k).into()).collect();
    let members = |items: &[&str], costs: &[i32]| {
        items
            .iter()
            .map(|key| RandomCostNode {
                key: (*key).into(),
                cost_groups: costs.to_vec(),
            })
            .collect()
    };
    rules.future_layout = Config {
        technologies: Some(TrackConfig {
            members: members(
                &[
                    "seasteads",
                    "advanced_ai",
                    "advanced_power_cells",
                    "cybernetics",
                    "smart_materials",
                    "predictive_systems",
                ],
                &[220_000, 230_000],
            ),
            entry_prerequisites: keys(&["robotics", "nanotechnology", "nuclear_fusion"]),
            terminals: keys(&["offworld_mission", "future_tech"]),
            max_existing_group_size: 6,
        }),
        civics: Some(TrackConfig {
            members: members(
                &[
                    "global_warming_mitigation",
                    "smart_power_doctrine",
                    "information_warfare",
                    "exodus_imperative",
                    "cultural_hegemony",
                ],
                &[320_000, 330_000],
            ),
            entry_prerequisites: keys(&["near_future_governance"]),
            terminals: keys(&["future_civic"]),
            max_existing_group_size: 5,
        }),
    };
    // In-game Gathering Storm Civics Tree reward icons and the expansion manual's
    // Future Era Technologies and Civics sections. See docs/research.md.
    let rewards = &mut rules.research_completion_rewards;
    rewards.technologies.insert(
        "seasteads".into(),
        ResearchCompletionReward {
            diplomatic_victory_points: 1,
            ..Default::default()
        },
    );
    for (envoys, civics) in [
        (
            1,
            &[
                "mysticism",
                "military_training",
                "theology",
                "naval_tradition",
                "mercenaries",
            ][..],
        ),
        (
            2,
            &[
                "colonialism",
                "opera_and_ballet",
                "natural_history",
                "scorched_earth",
            ],
        ),
        (
            3,
            &[
                "conservation",
                "cultural_heritage",
                "near_future_governance",
                "global_warming_mitigation",
            ],
        ),
    ] {
        for &civic in civics {
            rewards.civics.entry(civic.into()).or_default().envoys = envoys;
        }
    }
    for civic in [
        "state_workforce",
        "early_empire",
        "defensive_tactics",
        "recorded_history",
        "medieval_faires",
        "guilds",
        "civil_engineering",
        "nationalism",
        "mass_media",
        "mobilization",
        "globalization",
        "social_media",
        "near_future_governance",
    ] {
        rewards
            .civics
            .entry(civic.into())
            .or_default()
            .governor_titles = 1;
    }
    rewards
        .civics
        .entry("global_warming_mitigation".into())
        .or_default()
        .diplomatic_victory_points = 1;

    for (target, rows) in [
        (&mut rules.technologies, TECHNOLOGIES),
        (&mut rules.civics, CIVICS),
    ] {
        target.clear();
        for &(id, name, era, cost, prerequisites) in rows {
            target.insert(
                id.into(),
                ResearchDef {
                    name: name.into(),
                    era,
                    cost: cost * 100,
                    prerequisites: prerequisites.iter().map(|p| (*p).into()).collect(),
                    boost_description: String::new(),
                },
            );
        }
    }
}
