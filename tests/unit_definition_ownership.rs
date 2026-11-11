use c6_sim::{
    MovementPoints as Mp, Simulator,
    civilization::catalog,
    ids::{PlayerId, PlotId},
    model::{Terrain, Unit},
    query, readiness,
    rules::{Ruleset, StartMovementBonus, StartMovementCondition},
    setup::{GameConfig, new_game},
    standard_rules,
};
use std::sync::Arc;

fn bonus(condition: StartMovementCondition, amount: i32) -> Option<StartMovementBonus> {
    Some(StartMovementBonus { condition, amount })
}

#[test]
fn final_stock_retains_ordinary_capabilities_and_domain_owned_units() {
    let rules = Ruleset::stock();
    assert_eq!(
        rules.units["heavy_chariot"].start_movement_bonus,
        bonus(StartMovementCondition::OpenTerrain, 1)
    );
    assert!(rules.units["builder"].worker.repair);
    assert!(rules.units["military_engineer"].worker.clean_fallout);
    // These three formerly had unused baseline definitions. Religion owns their
    // complete definitions, including its intentionally distinct acquisition.
    for (id, faith, strength) in [
        ("missionary", 15_000, 100),
        ("apostle", 40_000, 110),
        ("inquisitor", 10_000, 70),
    ] {
        let d = &rules.units[id];
        assert_eq!((d.cost, d.gold_cost, d.faith_cost), (0, 0, faith));
        assert_eq!((d.movement, d.melee, d.charges), (4, strength, 3));
        assert!(d.requirements.technology.is_none());
        assert!(d.requirements.civic.is_none());
        assert!(d.requirements.resource.is_none());
    }
    // The clone still inherits unrelated ordinary capabilities.
    assert_eq!(
        rules.units["eagle_warrior"].can_fortify,
        rules.units["warrior"].can_fortify
    );
}

#[test]
fn unique_readiness_declares_sets_and_clears_custom_template_capabilities() {
    let mut rules = Ruleset::stock();
    rules.units.get_mut("warrior").unwrap().start_movement_bonus =
        bonus(StartMovementCondition::OpenTerrain, 7);
    rules.units.get_mut("warrior").unwrap().sight = 9;
    rules
        .units
        .get_mut("heavy_chariot")
        .unwrap()
        .start_movement_bonus = None;
    catalog::register(&mut rules);
    // Stats templates deliberately do not confer readiness on unspecified uniques.
    assert_eq!(rules.units["eagle_warrior"].start_movement_bonus, None);
    assert_eq!(rules.units["eagle_warrior"].sight, 9);
    for (id, condition, amount) in [
        (
            "maryannu_chariot_archer",
            StartMovementCondition::OpenTerrain,
            2,
        ),
        ("war_cart", StartMovementCondition::OpenTerrain, 1),
        ("berserker", StartMovementCondition::EnemyTerritory, 2),
        ("viking_longship", StartMovementCondition::CoastalWaters, 1),
    ] {
        assert_eq!(
            rules.units[id].start_movement_bonus,
            bonus(condition, amount),
            "{id}"
        );
    }
}

#[test]
#[should_panic(expected = "unique unit p51_mustang requires template fighter")]
fn missing_required_template_fails_instead_of_fabricating_default_unit() {
    let mut rules = Ruleset::stock();
    rules.units.remove("fighter");
    catalog::register(&mut rules);
}

#[test]
#[should_panic(expected = "ordinary unit already defined before standard installation: settler")]
fn ordinary_construction_does_not_silently_replace_existing_definitions() {
    let mut rules = Ruleset::stock();
    standard_rules::install(&mut rules);
}

#[test]
fn final_custom_and_stripped_definitions_remain_authoritative_after_snapshot_load() {
    let mut rules = Ruleset::stock();
    let mut custom = rules.units["heavy_chariot"].clone();
    custom.start_movement_bonus = bonus(StartMovementCondition::OpenTerrain, 3);
    rules.units.insert("custom_chariot".into(), custom);
    rules
        .units
        .get_mut("heavy_chariot")
        .unwrap()
        .start_movement_bonus = None;
    // Rules transport preserves definitions without reinstalling stock content.
    let rules: Ruleset = serde_json::from_str(&serde_json::to_string(&rules).unwrap()).unwrap();
    let mut game = new_game(
        &rules,
        GameConfig {
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    *game.board.get_mut(PlotId(0)).unwrap() = Default::default();
    game.board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Grassland;
    let mut ids = Vec::new();
    for kind in ["heavy_chariot", "custom_chariot"] {
        let id = game.units.insert(Unit {
            owner: PlayerId(0),
            kind: kind.into(),
            plot: PlotId(0),
            hp: 100,
            movement: Mp::from_whole(2),
            ..Default::default()
        });
        game.players.get_mut(PlayerId(0)).unwrap().units.push(id);
        ids.push(id);
    }
    let sim = Simulator::new(Arc::new(rules), game).unwrap();
    let loaded =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    for sim in [&sim, &loaded] {
        assert_eq!(
            readiness::movement_allowance(&sim.rules, &sim.game, ids[0]),
            Mp::from_whole(2)
        );
        assert_eq!(
            readiness::movement_allowance(&sim.rules, &sim.game, ids[1]),
            Mp::from_whole(5)
        );
        assert_eq!(
            query::unit_stats(&sim.rules, &sim.game, ids[1])
                .unwrap()
                .movement,
            Mp::from_whole(2)
        );
    }
}
