use c6_sim::model::BuildingKind;
use c6_sim::model::ImprovementKind;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::{model::Era, rules::Ruleset, standard_rules};
use std::collections::BTreeSet;

#[test]
fn standard_research_declarations_are_closed_and_acyclic() {
    let mut rules = Ruleset::default();
    standard_rules::install(&mut rules);
    for tree in [&rules.technologies, &rules.civics] {
        let mut reached = BTreeSet::new();
        loop {
            let before = reached.len();
            for (id, research) in tree {
                assert!(research.cost > 0, "{id}");
                for prerequisite in &research.prerequisites {
                    assert!(tree.contains_key(prerequisite), "{id}: {prerequisite}");
                }
                if research.prerequisites.iter().all(|p| reached.contains(p)) {
                    reached.insert(id.clone());
                }
            }
            if reached.len() == before {
                break;
            }
        }
        assert_eq!(reached.len(), tree.len(), "cycle in research graph");
    }
}

#[test]
fn gathering_storm_values_and_intermediate_unlocks() {
    let mut rules = Ruleset::default();
    standard_rules::install(&mut rules);
    assert_eq!(
        rules.technologies[&ResearchKey::Technology(TechnologyId::Apprenticeship)].cost,
        30_000
    );
    assert_eq!(
        rules.technologies[&ResearchKey::Technology(TechnologyId::MilitaryTactics)].prerequisites,
        [ResearchKey::Technology(TechnologyId::Mathematics)]
    );
    assert_eq!(
        rules.technologies[&ResearchKey::Technology(TechnologyId::Rifling)].prerequisites,
        [
            ResearchKey::Technology(TechnologyId::Ballistics),
            ResearchKey::Technology(TechnologyId::MilitaryScience)
        ]
    );
    assert_eq!(
        rules.technologies[&ResearchKey::Technology(TechnologyId::Buttress)].prerequisites,
        [
            ResearchKey::Technology(TechnologyId::Shipbuilding),
            ResearchKey::Technology(TechnologyId::Mathematics)
        ]
    );
    assert_eq!(
        rules.civics[&ResearchKey::Civic(CivicId::GamesAndRecreation)].cost,
        11_000
    );
    assert_eq!(
        rules.civics[&ResearchKey::Civic(CivicId::Mercantilism)].prerequisites,
        [ResearchKey::Civic(CivicId::Humanism)]
    );
    assert_eq!(
        rules.civics[&ResearchKey::Civic(CivicId::Democracy)].name,
        "Suffrage"
    );
    assert_eq!(
        rules.civics[&ResearchKey::Civic(CivicId::NearFutureGovernance)].era,
        Era::Information
    );
    assert_eq!(
        rules.technologies[&ResearchKey::Technology(TechnologyId::OffworldMission)].cost,
        250_000
    );
    // Future definitions declare costs; each Game owns its generated edges.
    assert!(
        rules.technologies[&ResearchKey::Technology(TechnologyId::FutureTech)]
            .prerequisites
            .is_empty()
    );
    let layout = c6_sim::research::layout::generate(&rules, &mut c6_sim::rng::Rng::new(0)).unwrap();
    assert_eq!(
        layout.technologies[&ResearchKey::Technology(TechnologyId::FutureTech)].prerequisites,
        [ResearchKey::Technology(TechnologyId::OffworldMission)]
    );
}

#[test]
fn ordinary_upgrade_chains_retain_intermediate_units_and_late_unlocks() {
    let rules = Ruleset::stock();
    for chain in [
        &[
            "warrior",
            "swordsman",
            "man_at_arms",
            "musketman",
            "line_infantry",
            "infantry",
            "mechanized_infantry",
        ][..],
        &["scout", "skirmisher", "ranger", "spec_ops"][..],
        &[
            "heavy_chariot",
            "knight",
            "cuirassier",
            "tank",
            "modern_armor",
        ][..],
        &["horseman", "courser", "cavalry", "helicopter"][..],
        &[
            "spearman",
            "pikeman",
            "pike_and_shot",
            "anti_tank_crew",
            "modern_at",
        ][..],
        &[
            "catapult",
            "trebuchet",
            "bombard",
            "artillery",
            "rocket_artillery",
        ][..],
        &["galley", "caravel", "ironclad", "destroyer"][..],
        &["quadrireme", "frigate", "battleship", "missile_cruiser"][..],
    ] {
        for pair in chain.windows(2) {
            assert_eq!(rules.units[pair[0]].upgrades_to.as_deref(), Some(pair[1]));
        }
    }
    for (id, unit) in &rules.units {
        if let Some(target) = &unit.upgrades_to {
            assert!(rules.units.contains_key(target), "{id}: {target}");
        }
        let mut seen = BTreeSet::new();
        let mut cursor = Some(id.as_str());
        while let Some(current) = cursor {
            assert!(seen.insert(current), "upgrade cycle from {id}");
            cursor = rules.units[current].upgrades_to.as_deref();
        }
    }
    assert_eq!(rules.units["knight"].cost, 22_000);
    assert_eq!(rules.units["tank"].melee, 85);
    assert_eq!(
        rules.units["rocket_artillery"].requirements.technology,
        Some(TechnologyId::GuidanceSystems)
    );
    assert_eq!(
        rules.units["helicopter"].requirements.technology,
        Some(TechnologyId::SyntheticMaterials)
    );
    assert_eq!(
        rules.units["frigate"].requirements.technology,
        Some(TechnologyId::SquareRigging)
    );
}

#[test]
fn ordinary_building_requirements_and_unpowered_values() {
    let rules = Ruleset::stock();
    assert_eq!(
        rules.buildings[BuildingKind::ResearchLab].yields.science,
        300
    );
    assert_eq!(
        rules.buildings[BuildingKind::StockExchange].yields.gold,
        400
    );
    assert_eq!(rules.buildings[BuildingKind::ShoppingMall].yields.gold, 200);
    assert_eq!(rules.buildings[BuildingKind::University].cost, 25_000);
    assert_eq!(
        rules.buildings[BuildingKind::RenaissanceWalls]
            .requirements
            .technology,
        Some(TechnologyId::SiegeTactics)
    );
    assert_eq!(
        rules.buildings[BuildingKind::Armory].prerequisite_building_any,
        [BuildingKind::Barracks, BuildingKind::Stable]
    );
    assert_eq!(
        rules.buildings[BuildingKind::BroadcastCenter].prerequisite_building_any,
        [BuildingKind::ArtMuseum, BuildingKind::ArchaeologicalMuseum]
    );
    assert_eq!(
        rules.buildings[BuildingKind::Barracks].mutually_exclusive_buildings,
        [BuildingKind::Stable]
    );
    for (id, building) in rules.buildings.iter() {
        assert!(
            rules.districts.contains_key(building.district),
            "{id}: {}",
            building.district
        );
        for other in building
            .prerequisite_building
            .iter()
            .chain(&building.prerequisite_building_any)
            .chain(&building.mutually_exclusive_buildings)
        {
            assert!(rules.buildings.contains_key(*other), "{id}: {other}");
        }
    }
}

#[test]
fn ordinary_improvement_research_stages_are_additive_and_pillage_safe() {
    use c6_sim::model::{Improvement, Player, Plot};
    let mut player = Player::default();
    let mut plot = Plot {
        improvement: Some(Improvement {
            kind: ImprovementKind::Mine,
            pillaged: false,
        }),
        ..Plot::default()
    };
    assert_eq!(
        standard_rules::improvement_yield_bonus(&player, &plot).production,
        0
    );
    player.technologies.extend([
        TechnologyId::Apprenticeship,
        TechnologyId::Industrialization,
        TechnologyId::SmartMaterials,
    ]);
    assert_eq!(
        standard_rules::improvement_yield_bonus(&player, &plot).production,
        300
    );
    plot.improvement.as_mut().unwrap().pillaged = true;
    assert_eq!(
        standard_rules::improvement_yield_bonus(&player, &plot).production,
        0
    );
    plot.improvement = Some(Improvement {
        kind: ImprovementKind::Camp,
        pillaged: false,
    });
    player.civics.insert(CivicId::Mercantilism);
    player.technologies.insert(TechnologyId::SyntheticMaterials);
    let bonus = standard_rules::improvement_yield_bonus(&player, &plot);
    assert_eq!((bonus.food, bonus.production, bonus.gold), (100, 100, 200));
    plot.road = c6_sim::RouteTier::Ancient;
    plot.route_pillaged = true;
    assert_eq!(
        standard_rules::improvement_yield_bonus(&player, &plot),
        bonus
    );
}
