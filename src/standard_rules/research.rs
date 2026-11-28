//! Stock Technology and Civics Tree definitions. See `docs/research.md`.
use crate::{
    model::Era,
    research::{
        ResearchKey,
        ResearchKey::{Civic as civic_key, Technology as tech},
        membership::{CivicId, TechnologyId},
    },
    rules::{ResearchCompletionReward, ResearchDef, Ruleset},
};
pub(crate) type Row = (ResearchKey, &'static str, Era, i32, &'static [ResearchKey]);

pub(crate) fn stock_tree_rows(kind: crate::research::ResearchKind) -> &'static [Row] {
    use crate::research::ResearchKind::{Civic, Technology};
    match kind {
        Technology => TECHNOLOGIES,
        Civic => CIVICS,
    }
}
#[rustfmt::skip]
const TECHNOLOGIES: &[Row] = &[
    (tech(TechnologyId::AnimalHusbandry), "Animal Husbandry", Era::Ancient, 25, &[]),
    (tech(TechnologyId::Archery), "Archery", Era::Ancient, 50, &[tech(TechnologyId::AnimalHusbandry)]),
    (tech(TechnologyId::Astrology), "Astrology", Era::Ancient, 50, &[]),
    (tech(TechnologyId::BronzeWorking), "Bronze Working", Era::Ancient, 80, &[tech(TechnologyId::Mining)]),
    (tech(TechnologyId::Irrigation), "Irrigation", Era::Ancient, 50, &[tech(TechnologyId::Pottery)]),
    (tech(TechnologyId::Masonry), "Masonry", Era::Ancient, 80, &[tech(TechnologyId::Mining)]),
    (tech(TechnologyId::Mining), "Mining", Era::Ancient, 25, &[]),
    (tech(TechnologyId::Pottery), "Pottery", Era::Ancient, 25, &[]),
    (tech(TechnologyId::Sailing), "Sailing", Era::Ancient, 50, &[]),
    (tech(TechnologyId::Wheel), "Wheel", Era::Ancient, 80, &[tech(TechnologyId::Mining)]),
    (tech(TechnologyId::Writing), "Writing", Era::Ancient, 50, &[tech(TechnologyId::Pottery)]),
    (tech(TechnologyId::CelestialNavigation), "Celestial Navigation", Era::Classical, 120, &[tech(TechnologyId::Sailing), tech(TechnologyId::Astrology)]),
    (tech(TechnologyId::Construction), "Construction", Era::Classical, 200, &[tech(TechnologyId::Masonry), tech(TechnologyId::HorsebackRiding)]),
    (tech(TechnologyId::Currency), "Currency", Era::Classical, 120, &[tech(TechnologyId::Writing)]),
    (tech(TechnologyId::Engineering), "Engineering", Era::Classical, 200, &[tech(TechnologyId::Wheel)]),
    (tech(TechnologyId::HorsebackRiding), "Horseback Riding", Era::Classical, 120, &[tech(TechnologyId::Archery)]),
    (tech(TechnologyId::IronWorking), "Iron Working", Era::Classical, 120, &[tech(TechnologyId::BronzeWorking)]),
    (tech(TechnologyId::Mathematics), "Mathematics", Era::Classical, 200, &[tech(TechnologyId::Currency)]),
    (tech(TechnologyId::Shipbuilding), "Shipbuilding", Era::Classical, 200, &[tech(TechnologyId::Sailing)]),
    (tech(TechnologyId::Apprenticeship), "Apprenticeship", Era::Medieval, 300, &[tech(TechnologyId::Currency), tech(TechnologyId::HorsebackRiding)]),
    (tech(TechnologyId::Buttress), "Buttress", Era::Medieval, 300, &[tech(TechnologyId::Shipbuilding), tech(TechnologyId::Mathematics)]),
    (tech(TechnologyId::Castles), "Castles", Era::Medieval, 390, &[tech(TechnologyId::Construction)]),
    (tech(TechnologyId::Education), "Education", Era::Medieval, 390, &[tech(TechnologyId::Mathematics), tech(TechnologyId::Apprenticeship)]),
    (tech(TechnologyId::Machinery), "Machinery", Era::Medieval, 300, &[tech(TechnologyId::IronWorking), tech(TechnologyId::Engineering)]),
    (tech(TechnologyId::MilitaryEngineering), "Military Engineering", Era::Medieval, 390, &[tech(TechnologyId::Construction)]),
    (tech(TechnologyId::MilitaryTactics), "Military Tactics", Era::Medieval, 300, &[tech(TechnologyId::Mathematics)]),
    (tech(TechnologyId::Stirrups), "Stirrups", Era::Medieval, 390, &[tech(TechnologyId::HorsebackRiding), tech(TechnologyId::Apprenticeship)]),
    (tech(TechnologyId::Astronomy), "Astronomy", Era::Renaissance, 730, &[tech(TechnologyId::Education)]),
    (tech(TechnologyId::Banking), "Banking", Era::Renaissance, 600, &[tech(TechnologyId::Education), tech(TechnologyId::Stirrups)]),
    (tech(TechnologyId::Cartography), "Cartography", Era::Renaissance, 600, &[tech(TechnologyId::Buttress)]),
    (tech(TechnologyId::Gunpowder), "Gunpowder", Era::Renaissance, 600, &[tech(TechnologyId::Apprenticeship), tech(TechnologyId::Stirrups), tech(TechnologyId::MilitaryEngineering)]),
    (tech(TechnologyId::MassProduction), "Mass Production", Era::Renaissance, 600, &[tech(TechnologyId::Education), tech(TechnologyId::Buttress), tech(TechnologyId::MilitaryTactics)]),
    (tech(TechnologyId::MetalCasting), "Metal Casting", Era::Renaissance, 730, &[tech(TechnologyId::Gunpowder)]),
    (tech(TechnologyId::Printing), "Printing", Era::Renaissance, 600, &[tech(TechnologyId::Machinery)]),
    (tech(TechnologyId::SiegeTactics), "Siege Tactics", Era::Renaissance, 730, &[tech(TechnologyId::Castles)]),
    (tech(TechnologyId::SquareRigging), "Square Rigging", Era::Renaissance, 730, &[tech(TechnologyId::Cartography)]),
    (tech(TechnologyId::Ballistics), "Ballistics", Era::Industrial, 930, &[tech(TechnologyId::MetalCasting)]),
    (tech(TechnologyId::Economics), "Economics", Era::Industrial, 1070, &[tech(TechnologyId::ScientificTheory), tech(TechnologyId::MetalCasting)]),
    (tech(TechnologyId::Industrialization), "Industrialization", Era::Industrial, 930, &[tech(TechnologyId::SquareRigging), tech(TechnologyId::MassProduction)]),
    (tech(TechnologyId::MilitaryScience), "Military Science", Era::Industrial, 930, &[tech(TechnologyId::SiegeTactics), tech(TechnologyId::Printing)]),
    (tech(TechnologyId::Rifling), "Rifling", Era::Industrial, 1070, &[tech(TechnologyId::Ballistics), tech(TechnologyId::MilitaryScience)]),
    (tech(TechnologyId::Sanitation), "Sanitation", Era::Industrial, 1070, &[tech(TechnologyId::ScientificTheory)]),
    (tech(TechnologyId::ScientificTheory), "Scientific Theory", Era::Industrial, 930, &[tech(TechnologyId::Astronomy), tech(TechnologyId::Banking)]),
    (tech(TechnologyId::SteamPower), "Steam Power", Era::Industrial, 1070, &[tech(TechnologyId::Industrialization)]),
    (tech(TechnologyId::Chemistry), "Chemistry", Era::Modern, 1370, &[tech(TechnologyId::Sanitation), tech(TechnologyId::ReplaceableParts)]),
    (tech(TechnologyId::Combustion), "Combustion", Era::Modern, 1370, &[tech(TechnologyId::Steel), tech(TechnologyId::Refining)]),
    (tech(TechnologyId::Electricity), "Electricity", Era::Modern, 1370, &[tech(TechnologyId::SteamPower)]),
    (tech(TechnologyId::Flight), "Flight", Era::Modern, 1250, &[tech(TechnologyId::Industrialization), tech(TechnologyId::ScientificTheory)]),
    (tech(TechnologyId::Radio), "Radio", Era::Modern, 1370, &[tech(TechnologyId::SteamPower), tech(TechnologyId::Flight)]),
    (tech(TechnologyId::Refining), "Refining", Era::Modern, 1250, &[tech(TechnologyId::Rifling)]),
    (tech(TechnologyId::ReplaceableParts), "Replaceable Parts", Era::Modern, 1250, &[tech(TechnologyId::Economics)]),
    (tech(TechnologyId::Steel), "Steel", Era::Modern, 1250, &[tech(TechnologyId::Rifling)]),
    (tech(TechnologyId::AdvancedBallistics), "Advanced Ballistics", Era::Atomic, 1480, &[tech(TechnologyId::ReplaceableParts), tech(TechnologyId::Steel)]),
    (tech(TechnologyId::AdvancedFlight), "Advanced Flight", Era::Atomic, 1480, &[tech(TechnologyId::Radio)]),
    (tech(TechnologyId::CombinedArms), "Combined Arms", Era::Atomic, 1480, &[tech(TechnologyId::Steel), tech(TechnologyId::Combustion)]),
    (tech(TechnologyId::Computers), "Computers", Era::Atomic, 1660, &[tech(TechnologyId::Electricity), tech(TechnologyId::Radio)]),
    (tech(TechnologyId::NuclearFission), "Nuclear Fission", Era::Atomic, 1660, &[tech(TechnologyId::AdvancedBallistics), tech(TechnologyId::CombinedArms)]),
    (tech(TechnologyId::Plastics), "Plastics", Era::Atomic, 1480, &[tech(TechnologyId::Combustion)]),
    (tech(TechnologyId::Rocketry), "Rocketry", Era::Atomic, 1480, &[tech(TechnologyId::Radio), tech(TechnologyId::Chemistry)]),
    (tech(TechnologyId::SyntheticMaterials), "Synthetic Materials", Era::Atomic, 1660, &[tech(TechnologyId::Plastics)]),
    (tech(TechnologyId::Composites), "Composites", Era::Information, 1850, &[tech(TechnologyId::SyntheticMaterials)]),
    (tech(TechnologyId::GuidanceSystems), "Guidance Systems", Era::Information, 1850, &[tech(TechnologyId::Rocketry), tech(TechnologyId::AdvancedBallistics)]),
    (tech(TechnologyId::Lasers), "Lasers", Era::Information, 1850, &[tech(TechnologyId::NuclearFission)]),
    (tech(TechnologyId::Nanotechnology), "Nanotechnology", Era::Information, 2155, &[tech(TechnologyId::Composites)]),
    (tech(TechnologyId::NuclearFusion), "Nuclear Fusion", Era::Information, 2155, &[tech(TechnologyId::Lasers)]),
    (tech(TechnologyId::Robotics), "Robotics", Era::Information, 2155, &[tech(TechnologyId::Computers), tech(TechnologyId::Satellites), tech(TechnologyId::GuidanceSystems), tech(TechnologyId::Lasers)]),
    (tech(TechnologyId::Satellites), "Satellites", Era::Information, 1850, &[tech(TechnologyId::AdvancedFlight), tech(TechnologyId::Rocketry)]),
    (tech(TechnologyId::StealthTechnology), "Stealth Technology", Era::Information, 1850, &[tech(TechnologyId::SyntheticMaterials)]),
    (tech(TechnologyId::Telecommunications), "Telecommunications", Era::Information, 1850, &[tech(TechnologyId::Computers)]),
    (tech(TechnologyId::AdvancedAi), "Advanced AI", Era::Future, 2200, &[]),
    (tech(TechnologyId::AdvancedPowerCells), "Advanced Power Cells", Era::Future, 2200, &[]),
    (tech(TechnologyId::Cybernetics), "Cybernetics", Era::Future, 2200, &[]),
    (tech(TechnologyId::FutureTech), "Future Tech", Era::Future, 2600, &[]),
    (tech(TechnologyId::OffworldMission), "Offworld Mission", Era::Future, 2500, &[]),
    (tech(TechnologyId::PredictiveSystems), "Predictive Systems", Era::Future, 2200, &[]),
    (tech(TechnologyId::Seasteads), "Seasteads", Era::Future, 2200, &[]),
    (tech(TechnologyId::SmartMaterials), "Smart Materials", Era::Future, 2200, &[]),
];
#[rustfmt::skip]
const CIVICS: &[Row] = &[
    (civic_key(CivicId::CodeOfLaws), "Code of Laws", Era::Ancient, 20, &[]),
    (civic_key(CivicId::Craftsmanship), "Craftsmanship", Era::Ancient, 40, &[civic_key(CivicId::CodeOfLaws)]),
    (civic_key(CivicId::EarlyEmpire), "Early Empire", Era::Ancient, 70, &[civic_key(CivicId::ForeignTrade)]),
    (civic_key(CivicId::ForeignTrade), "Foreign Trade", Era::Ancient, 40, &[civic_key(CivicId::CodeOfLaws)]),
    (civic_key(CivicId::MilitaryTradition), "Military Tradition", Era::Ancient, 50, &[civic_key(CivicId::Craftsmanship)]),
    (civic_key(CivicId::Mysticism), "Mysticism", Era::Ancient, 50, &[civic_key(CivicId::ForeignTrade)]),
    (civic_key(CivicId::StateWorkforce), "State Workforce", Era::Ancient, 70, &[civic_key(CivicId::Craftsmanship)]),
    (civic_key(CivicId::DefensiveTactics), "Defensive Tactics", Era::Classical, 175, &[civic_key(CivicId::GamesAndRecreation), civic_key(CivicId::PoliticalPhilosophy)]),
    (civic_key(CivicId::DramaAndPoetry), "Drama and Poetry", Era::Classical, 110, &[civic_key(CivicId::EarlyEmpire)]),
    (civic_key(CivicId::GamesAndRecreation), "Games and Recreation", Era::Classical, 110, &[civic_key(CivicId::StateWorkforce)]),
    (civic_key(CivicId::MilitaryTraining), "Military Training", Era::Classical, 120, &[civic_key(CivicId::MilitaryTradition), civic_key(CivicId::GamesAndRecreation)]),
    (civic_key(CivicId::PoliticalPhilosophy), "Political Philosophy", Era::Classical, 110, &[civic_key(CivicId::StateWorkforce), civic_key(CivicId::EarlyEmpire)]),
    (civic_key(CivicId::RecordedHistory), "Recorded History", Era::Classical, 175, &[civic_key(CivicId::PoliticalPhilosophy), civic_key(CivicId::DramaAndPoetry)]),
    (civic_key(CivicId::Theology), "Theology", Era::Classical, 120, &[civic_key(CivicId::DramaAndPoetry), civic_key(CivicId::Mysticism)]),
    (civic_key(CivicId::CivilService), "Civil Service", Era::Medieval, 300, &[civic_key(CivicId::DefensiveTactics), civic_key(CivicId::RecordedHistory)]),
    (civic_key(CivicId::DivineRight), "Divine Right", Era::Medieval, 340, &[civic_key(CivicId::CivilService), civic_key(CivicId::Theology)]),
    (civic_key(CivicId::Feudalism), "Feudalism", Era::Medieval, 300, &[civic_key(CivicId::DefensiveTactics)]),
    (civic_key(CivicId::Guilds), "Guilds", Era::Medieval, 420, &[civic_key(CivicId::Feudalism), civic_key(CivicId::CivilService)]),
    (civic_key(CivicId::MedievalFaires), "Medieval Faires", Era::Medieval, 420, &[civic_key(CivicId::Feudalism)]),
    (civic_key(CivicId::Mercenaries), "Mercenaries", Era::Medieval, 340, &[civic_key(CivicId::MilitaryTraining), civic_key(CivicId::Feudalism)]),
    (civic_key(CivicId::NavalTradition), "Naval Tradition", Era::Medieval, 220, &[civic_key(CivicId::DefensiveTactics)]),
    (civic_key(CivicId::DiplomaticService), "Diplomatic Service", Era::Renaissance, 600, &[civic_key(CivicId::Guilds)]),
    (civic_key(CivicId::Exploration), "Exploration", Era::Renaissance, 440, &[civic_key(CivicId::Mercenaries), civic_key(CivicId::MedievalFaires)]),
    (civic_key(CivicId::Humanism), "Humanism", Era::Renaissance, 600, &[civic_key(CivicId::MedievalFaires), civic_key(CivicId::Guilds)]),
    (civic_key(CivicId::Mercantilism), "Mercantilism", Era::Renaissance, 720, &[civic_key(CivicId::Humanism)]),
    (civic_key(CivicId::ReformedChurch), "Reformed Church", Era::Renaissance, 440, &[civic_key(CivicId::Guilds), civic_key(CivicId::DivineRight)]),
    (civic_key(CivicId::Enlightenment), "The Enlightenment", Era::Renaissance, 720, &[civic_key(CivicId::Humanism), civic_key(CivicId::DiplomaticService)]),
    (civic_key(CivicId::CivilEngineering), "Civil Engineering", Era::Industrial, 1010, &[civic_key(CivicId::Mercantilism)]),
    (civic_key(CivicId::Colonialism), "Colonialism", Era::Industrial, 800, &[civic_key(CivicId::Mercantilism)]),
    (civic_key(CivicId::Nationalism), "Nationalism", Era::Industrial, 1010, &[civic_key(CivicId::Enlightenment)]),
    (civic_key(CivicId::NaturalHistory), "Natural History", Era::Industrial, 1050, &[civic_key(CivicId::Colonialism)]),
    (civic_key(CivicId::OperaAndBallet), "Opera and Ballet", Era::Industrial, 800, &[civic_key(CivicId::Enlightenment)]),
    (civic_key(CivicId::ScorchedEarth), "Scorched Earth", Era::Industrial, 1210, &[civic_key(CivicId::Nationalism)]),
    (civic_key(CivicId::Urbanization), "Urbanization", Era::Industrial, 1210, &[civic_key(CivicId::CivilEngineering), civic_key(CivicId::Nationalism)]),
    (civic_key(CivicId::Capitalism), "Capitalism", Era::Modern, 1580, &[civic_key(CivicId::MassMedia)]),
    (civic_key(CivicId::Communism), "Class Struggle", Era::Modern, 1640, &[civic_key(CivicId::Ideology)]),
    (civic_key(CivicId::Conservation), "Conservation", Era::Modern, 1540, &[civic_key(CivicId::NaturalHistory)]),
    (civic_key(CivicId::Ideology), "Ideology", Era::Modern, 1640, &[civic_key(CivicId::MassMedia), civic_key(CivicId::Mobilization)]),
    (civic_key(CivicId::MassMedia), "Mass Media", Era::Modern, 1540, &[civic_key(CivicId::NaturalHistory), civic_key(CivicId::Urbanization)]),
    (civic_key(CivicId::Mobilization), "Mobilization", Era::Modern, 1540, &[civic_key(CivicId::Urbanization), civic_key(CivicId::ScorchedEarth)]),
    (civic_key(CivicId::NuclearProgram), "Nuclear Program", Era::Modern, 1715, &[civic_key(CivicId::Ideology)]),
    (civic_key(CivicId::Democracy), "Suffrage", Era::Modern, 1640, &[civic_key(CivicId::Ideology)]),
    (civic_key(CivicId::Fascism), "Totalitarianism", Era::Modern, 1640, &[civic_key(CivicId::Ideology)]),
    (civic_key(CivicId::ColdWar), "Cold War", Era::Atomic, 2185, &[civic_key(CivicId::Ideology)]),
    (civic_key(CivicId::CulturalHeritage), "Cultural Heritage", Era::Atomic, 1955, &[civic_key(CivicId::Conservation)]),
    (civic_key(CivicId::ProfessionalSports), "Professional Sports", Era::Atomic, 2185, &[civic_key(CivicId::Ideology)]),
    (civic_key(CivicId::RapidDeployment), "Rapid Deployment", Era::Atomic, 2415, &[civic_key(CivicId::ColdWar)]),
    (civic_key(CivicId::SpaceRace), "Space Race", Era::Atomic, 2415, &[civic_key(CivicId::ColdWar)]),
    (civic_key(CivicId::DigitalDemocracy), "Distributed Sovereignty", Era::Information, 3000, &[civic_key(CivicId::Globalization), civic_key(CivicId::SocialMedia)]),
    (civic_key(CivicId::Environmentalism), "Environmentalism", Era::Information, 2880, &[civic_key(CivicId::CulturalHeritage), civic_key(CivicId::RapidDeployment)]),
    (civic_key(CivicId::Globalization), "Globalization", Era::Information, 2880, &[civic_key(CivicId::RapidDeployment), civic_key(CivicId::SpaceRace)]),
    (civic_key(CivicId::NearFutureGovernance), "Near Future Governance", Era::Information, 3100, &[civic_key(CivicId::Environmentalism), civic_key(CivicId::Globalization)]),
    (civic_key(CivicId::SyntheticTechnocracy), "Optimization Imperative", Era::Information, 3000, &[civic_key(CivicId::Globalization), civic_key(CivicId::SocialMedia)]),
    (civic_key(CivicId::SocialMedia), "Social Media", Era::Information, 2880, &[civic_key(CivicId::SpaceRace), civic_key(CivicId::ProfessionalSports)]),
    (civic_key(CivicId::CorporateLibertarianism), "Venture Politics", Era::Information, 3000, &[civic_key(CivicId::Globalization), civic_key(CivicId::SocialMedia)]),
    (civic_key(CivicId::CulturalHegemony), "Cultural Hegemony", Era::Future, 3200, &[]),
    (civic_key(CivicId::ExodusImperative), "Exodus Imperative", Era::Future, 3200, &[]),
    (civic_key(CivicId::FutureCivic), "Future Civic", Era::Future, 3500, &[]),
    (civic_key(CivicId::GlobalWarmingMitigation), "Global Warming Mitigation", Era::Future, 3200, &[]),
    (civic_key(CivicId::InformationWarfare), "Information Warfare", Era::Future, 3200, &[]),
    (civic_key(CivicId::SmartPowerDoctrine), "Smart Power Doctrine", Era::Future, 3200, &[]),
];
pub(super) fn install(rules: &mut Ruleset) {
    use crate::research::layout::{Config, RandomCostNode, TrackConfig};
    let keys = |items: &[ResearchKey]| items.to_vec();
    let members = |items: &[ResearchKey], costs: &[i32]| {
        items
            .iter()
            .map(|key| RandomCostNode {
                key: *key,
                cost_groups: costs.to_vec(),
            })
            .collect()
    };
    rules.future_layout = Config {
        technologies: Some(TrackConfig {
            members: members(
                &[
                    tech(TechnologyId::Seasteads),
                    tech(TechnologyId::AdvancedAi),
                    tech(TechnologyId::AdvancedPowerCells),
                    tech(TechnologyId::Cybernetics),
                    tech(TechnologyId::SmartMaterials),
                    tech(TechnologyId::PredictiveSystems),
                ],
                &[220_000, 230_000],
            ),
            entry_prerequisites: keys(&[
                tech(TechnologyId::Robotics),
                tech(TechnologyId::Nanotechnology),
                tech(TechnologyId::NuclearFusion),
            ]),
            terminals: keys(&[
                tech(TechnologyId::OffworldMission),
                tech(TechnologyId::FutureTech),
            ]),
            max_existing_group_size: 6,
        }),
        civics: Some(TrackConfig {
            members: members(
                &[
                    civic_key(CivicId::GlobalWarmingMitigation),
                    civic_key(CivicId::SmartPowerDoctrine),
                    civic_key(CivicId::InformationWarfare),
                    civic_key(CivicId::ExodusImperative),
                    civic_key(CivicId::CulturalHegemony),
                ],
                &[320_000, 330_000],
            ),
            entry_prerequisites: keys(&[civic_key(CivicId::NearFutureGovernance)]),
            terminals: keys(&[civic_key(CivicId::FutureCivic)]),
            max_existing_group_size: 5,
        }),
    };
    // In-game Gathering Storm Civics Tree reward icons and the expansion manual's
    // Future Era Technologies and Civics sections. See docs/research.md.
    let rewards = &mut rules.research_completion_rewards;
    rewards.technologies.insert(
        tech(TechnologyId::Seasteads).into(),
        ResearchCompletionReward {
            diplomatic_victory_points: 1,
            ..Default::default()
        },
    );
    for (envoys, civics) in [
        (
            1,
            &[
                civic_key(CivicId::Mysticism),
                civic_key(CivicId::MilitaryTraining),
                civic_key(CivicId::Theology),
                civic_key(CivicId::NavalTradition),
                civic_key(CivicId::Mercenaries),
            ][..],
        ),
        (
            2,
            &[
                civic_key(CivicId::Colonialism),
                civic_key(CivicId::OperaAndBallet),
                civic_key(CivicId::NaturalHistory),
                civic_key(CivicId::ScorchedEarth),
            ],
        ),
        (
            3,
            &[
                civic_key(CivicId::Conservation),
                civic_key(CivicId::CulturalHeritage),
                civic_key(CivicId::NearFutureGovernance),
                civic_key(CivicId::GlobalWarmingMitigation),
            ],
        ),
    ] {
        for &civic in civics {
            rewards.civics.entry(civic.into()).or_default().envoys = envoys;
        }
    }
    for civic in [
        civic_key(CivicId::StateWorkforce),
        civic_key(CivicId::EarlyEmpire),
        civic_key(CivicId::DefensiveTactics),
        civic_key(CivicId::RecordedHistory),
        civic_key(CivicId::MedievalFaires),
        civic_key(CivicId::Guilds),
        civic_key(CivicId::CivilEngineering),
        civic_key(CivicId::Nationalism),
        civic_key(CivicId::MassMedia),
        civic_key(CivicId::Mobilization),
        civic_key(CivicId::Globalization),
        civic_key(CivicId::SocialMedia),
        civic_key(CivicId::NearFutureGovernance),
    ] {
        rewards
            .civics
            .entry(civic.into())
            .or_default()
            .governor_titles = 1;
    }
    rewards
        .civics
        .entry(civic_key(CivicId::GlobalWarmingMitigation).into())
        .or_default()
        .diplomatic_victory_points = 1;

    for (target, rows) in [
        (&mut rules.technologies, TECHNOLOGIES),
        (&mut rules.civics, CIVICS),
    ] {
        target.clear();
        for &(id, name, era, cost, prerequisites) in rows {
            target.insert(
                id,
                ResearchDef {
                    name: name.into(),
                    era,
                    cost: cost * 100,
                    prerequisites: prerequisites.to_vec(),
                    boost_description: String::new(),
                },
            );
        }
    }
}
