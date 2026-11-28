use c6_sim::rules::{Ruleset, StartMovementBonus, StartMovementCondition};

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
        ("inquisitor", 10_000, 75),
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
