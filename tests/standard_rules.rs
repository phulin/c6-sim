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
    assert_eq!(rules.technologies["apprenticeship"].cost, 30_000);
    assert_eq!(
        rules.technologies["military_tactics"].prerequisites,
        ["mathematics"]
    );
    assert_eq!(
        rules.technologies["rifling"].prerequisites,
        ["ballistics", "military_science"]
    );
    assert_eq!(
        rules.technologies["buttress"].prerequisites,
        ["shipbuilding", "mathematics"]
    );
    assert_eq!(rules.civics["games_and_recreation"].cost, 11_000);
    assert_eq!(rules.civics["mercantilism"].prerequisites, ["humanism"]);
    assert_eq!(rules.civics["democracy"].name, "Suffrage");
    assert_eq!(rules.civics["near_future_governance"].era, Era::Information);
    assert_eq!(rules.technologies["offworld_mission"].cost, 250_000);
    // Future definitions declare costs; each Game owns its generated edges.
    assert!(rules.technologies["future_tech"].prerequisites.is_empty());
    let layout = c6_sim::research::layout::generate(&rules, &mut c6_sim::rng::Rng::new(0)).unwrap();
    assert_eq!(
        layout.technologies["future_tech"].prerequisites,
        ["offworld_mission"]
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
        rules.units["rocket_artillery"]
            .requirements
            .technology
            .as_deref(),
        Some("guidance_systems")
    );
    assert_eq!(
        rules.units["helicopter"].requirements.technology.as_deref(),
        Some("synthetic_materials")
    );
    assert_eq!(
        rules.units["frigate"].requirements.technology.as_deref(),
        Some("square_rigging")
    );
}

#[test]
fn ordinary_building_requirements_and_unpowered_values() {
    let rules = Ruleset::stock();
    assert_eq!(rules.buildings["research_lab"].yields.science, 300);
    assert_eq!(rules.buildings["stock_exchange"].yields.gold, 400);
    assert_eq!(rules.buildings["shopping_mall"].yields.gold, 200);
    assert_eq!(rules.buildings["university"].cost, 25_000);
    assert_eq!(
        rules.buildings["renaissance_walls"]
            .requirements
            .technology
            .as_deref(),
        Some("siege_tactics")
    );
    assert_eq!(
        rules.buildings["armory"].prerequisite_building_any,
        ["barracks", "stable"]
    );
    assert_eq!(
        rules.buildings["broadcast_center"].prerequisite_building_any,
        ["art_museum", "archaeological_museum"]
    );
    assert_eq!(
        rules.buildings["barracks"].mutually_exclusive_buildings,
        ["stable"]
    );
    for (id, building) in &rules.buildings {
        assert!(
            rules.districts.contains_key(&building.district),
            "{id}: {}",
            building.district
        );
        for other in building
            .prerequisite_building
            .iter()
            .chain(&building.prerequisite_building_any)
            .chain(&building.mutually_exclusive_buildings)
        {
            assert!(rules.buildings.contains_key(other), "{id}: {other}");
        }
    }
}

#[test]
fn ordinary_improvement_research_stages_are_additive_and_pillage_safe() {
    use c6_sim::model::{Improvement, Player, Plot};
    let mut player = Player::default();
    let mut plot = Plot {
        improvement: Some(Improvement {
            kind: "mine".into(),
            pillaged: false,
        }),
        ..Plot::default()
    };
    assert_eq!(
        standard_rules::improvement_yield_bonus(&player, &plot).production,
        0
    );
    player
        .technologies
        .extend(["apprenticeship", "industrialization", "smart_materials"].map(String::from));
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
        kind: "camp".into(),
        pillaged: false,
    });
    player.civics.insert("mercantilism".into());
    player.technologies.insert("synthetic_materials".into());
    let bonus = standard_rules::improvement_yield_bonus(&player, &plot);
    assert_eq!((bonus.food, bonus.production, bonus.gold), (100, 100, 200));
    plot.road = c6_sim::RouteTier::Ancient;
    plot.route_pillaged = true;
    assert_eq!(
        standard_rules::improvement_yield_bonus(&player, &plot),
        bonus
    );
}
