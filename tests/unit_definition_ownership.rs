use c6_sim::model::UnitKind;
use c6_sim::rules::{Ruleset, StartMovementBonus, StartMovementCondition};

fn bonus(condition: StartMovementCondition, amount: i32) -> Option<StartMovementBonus> {
    Some(StartMovementBonus { condition, amount })
}

#[test]
fn final_stock_retains_ordinary_capabilities_and_domain_owned_units() {
    let rules = Ruleset::stock();
    assert_eq!(
        rules.units[UnitKind::HeavyChariot].start_movement_bonus,
        bonus(StartMovementCondition::OpenTerrain, 1)
    );
    assert!(rules.units[UnitKind::Builder].worker.repair);
    assert!(rules.units[UnitKind::MilitaryEngineer].worker.clean_fallout);
    // These three formerly had unused baseline definitions. Religion owns their
    // complete definitions, including its intentionally distinct acquisition.
    for (id, faith, strength) in [
        (UnitKind::Missionary, 15_000, 100),
        (UnitKind::Apostle, 40_000, 110),
        (UnitKind::Inquisitor, 10_000, 75),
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
        rules.units[UnitKind::EagleWarrior].can_fortify,
        rules.units[UnitKind::Warrior].can_fortify
    );
}
