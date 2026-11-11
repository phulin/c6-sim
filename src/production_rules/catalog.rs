//! Stock authoring compiler. Called once by the stock Ruleset builder; never by
//! evaluation. Serialized declarations are the canonical unit-rate definitions.
use super::*;
use crate::civilization::{Ability, traits::Trait};
use crate::ordinary_content::{self, PolicyEffect, ProductionSelector, WonderEffect};

fn rule(
    source: ProductionRuleSource,
    selector: UnitSelector,
    percent: i32,
    scope: ProductionScope,
) -> UnitProductionRule {
    UnitProductionRule {
        id: String::new(),
        source,
        selector,
        percent,
        scope,
        requires: None,
        scale: None,
    }
}
fn military() -> UnitSelector {
    UnitSelector::Military {
        through: Era::Future,
    }
}
fn classes(classes: Vec<UnitClass>) -> UnitSelector {
    UnitSelector::Classes {
        classes,
        through: Era::Future,
    }
}
fn compile_selector(selector: ProductionSelector) -> Option<UnitSelector> {
    Some(match selector {
        ProductionSelector::Unit(k) => UnitSelector::Key(k.into()),
        ProductionSelector::Classes(c, through) => UnitSelector::Classes {
            classes: c.to_vec(),
            through,
        },
        ProductionSelector::ClassesBetween(c, from, through) => UnitSelector::ClassesBetween {
            classes: c.to_vec(),
            from,
            through,
        },
        ProductionSelector::Military => UnitSelector::CombatStrength,
        ProductionSelector::Naval(through) => UnitSelector::Naval { through },
        ProductionSelector::AircraftAndCarriers => UnitSelector::AircraftAndCarriers,
        ProductionSelector::AllUnitsExceptRockBands => {
            UnitSelector::ExceptKeys(vec!["rock_band".into()])
        }
        _ => return None,
    })
}
/// Compile stock authoring families to one unit-rate representation. Callers
/// editing an existing Ruleset change its declarations directly, without a global
/// content lookup or a hidden recompile on load/query.
pub fn compile(rules: &Ruleset) -> Vec<UnitProductionRule> {
    use ProductionFactKind as Fact;
    use ProductionRuleSource as Source;
    use ProductionScope::{City, Empire};
    let mut out = Vec::new();
    for policy in ordinary_content::policy_rules() {
        if !rules.policies.contains_key(policy.key) {
            continue;
        }
        for effect in &policy.effects {
            if let PolicyEffect::Production(selector, percent) = effect
                && let Some(selector) = compile_selector(*selector)
            {
                out.push(rule(
                    Source::Policy(policy.key.into()),
                    selector,
                    *percent,
                    Empire,
                ));
            }
        }
    }
    for wonder in ordinary_content::wonder_rules() {
        if !rules.wonders.contains_key(wonder.key) {
            continue;
        }
        for effect in &wonder.effects {
            match effect {
                WonderEffect::UnitProduction { class, percent } => out.push(rule(
                    Source::Wonder(wonder.key.into()),
                    classes(vec![*class]),
                    *percent,
                    Empire,
                )),
                // Existing bounded Kilwa semantics: 15 local with at least one,
                // another 15 empire-wide with two militaristic suzerain states.
                WonderEffect::SuzerainYieldPercent(_) => {
                    let mut local = rule(
                        Source::Wonder(wonder.key.into()),
                        UnitSelector::CombatStrength,
                        15,
                        City,
                    );
                    local.requires = Some(Fact::MilitaristicSuzerains);
                    out.push(local);
                    let mut empire = rule(
                        Source::Wonder(wonder.key.into()),
                        UnitSelector::CombatStrength,
                        15,
                        Empire,
                    );
                    empire.requires = Some(Fact::MultipleMilitaristicSuzerains);
                    out.push(empire);
                }
                _ => {}
            }
        }
    }
    for building in ordinary_content::INFRASTRUCTURE {
        for effect in building.effects {
            if let ordinary_content::InfrastructureEffect::SettlerProduction(percent) = effect {
                out.push(rule(
                    Source::Building(building.key.into()),
                    UnitSelector::Key("settler".into()),
                    *percent,
                    City,
                ));
            }
        }
    }
    for (source, abilities) in rules
        .civilizations
        .iter()
        .map(|(k, d)| (Source::Civilization(k.clone()), &d.abilities))
        .chain(
            rules
                .leaders
                .iter()
                .map(|(k, d)| (Source::Leader(k.clone()), &d.abilities)),
        )
    {
        for ability in abilities {
            let declaration = match ability {
                Ability::UnitClassProduction { class, percent } => Some(rule(
                    source.clone(),
                    classes(vec![*class]),
                    *percent,
                    Empire,
                )),
                Ability::Rule(Trait::SongsOfJeli) => {
                    Some(rule(source.clone(), UnitSelector::All, -30, Empire))
                }
                Ability::Rule(Trait::WorkshopWorld) => Some(rule(
                    source.clone(),
                    UnitSelector::Key("military_engineer".into()),
                    100,
                    Empire,
                )),
                Ability::Rule(Trait::CitadelCivilization | Trait::Bannockburn) => {
                    let mut declaration = rule(source.clone(), UnitSelector::All, 100, Empire);
                    declaration.requires = Some(Fact::TimedProductionGrantActive);
                    Some(declaration)
                }
                _ => None,
            };
            if let Some(declaration) = declaration {
                out.push(declaration);
            }
        }
    }
    out.push(rule(
        Source::District("cothon".into()),
        UnitSelector::Any(vec![
            UnitSelector::Key("settler".into()),
            UnitSelector::Domain(Domain::Sea),
        ]),
        50,
        City,
    ));
    out.push(rule(
        Source::Pantheon("god_of_the_forge".into()),
        UnitSelector::Military {
            through: Era::Classical,
        },
        25,
        Empire,
    ));
    let mut mechanic = |fact, selector, percent, scaled| {
        let mut declaration = rule(Source::Mechanic(fact), selector, percent, Empire);
        if scaled {
            declaration.scale = Some(fact);
        } else {
            declaration.requires = Some(fact);
        }
        out.push(declaration);
    };
    mechanic(Fact::CaptureProductionWindow, UnitSelector::All, 20, false);
    mechanic(
        Fact::IbrahimEstablished,
        UnitSelector::ExceptKeys(
            [
                "builder",
                "settler",
                "trader",
                "missionary",
                "apostle",
                "inquisitor",
                "guru",
            ]
            .map(Into::into)
            .to_vec(),
        ),
        20,
        false,
    );
    mechanic(Fact::GoldenToArms, military(), 15, false);
    mechanic(
        Fact::MercenaryProductionPenaltyEnactments,
        military(),
        -50,
        true,
    );
    mechanic(
        Fact::MercenaryProductionBoostEnactments,
        military(),
        100,
        true,
    );
    mechanic(Fact::AlliedCommonWar, UnitSelector::All, 15, false);
    mechanic(
        Fact::PersistentMilitaryProductionGrant,
        UnitSelector::MeleeStrength,
        1,
        true,
    );
    mechanic(
        Fact::PersistentNavalRangedProductionGrant,
        classes(vec![UnitClass::NavalRanged]),
        1,
        true,
    );
    mechanic(
        Fact::PersistentNavalRaiderProductionGrant,
        classes(vec![UnitClass::NavalRaider]),
        1,
        true,
    );
    // Industries, corporations and products share the same unit selectors and
    // additive stage. Their actual local instances are resolved by the adapter.
    for (resources, selector) in [
        (
            &["citrus", "cotton", "ivory", "tobacco", "whales"][..],
            military(),
        ),
        (
            &["furs", "olives"][..],
            classes(vec![
                UnitClass::Civilian,
                UnitClass::Religious,
                UnitClass::Support,
            ]),
        ),
    ] {
        for resource in resources {
            out.push(rule(
                Source::Industry((*resource).into()),
                selector.clone(),
                30,
                City,
            ));
            out.push(rule(
                Source::Corporation((*resource).into()),
                selector.clone(),
                60,
                City,
            ));
            out.push(rule(
                Source::Product((*resource).into()),
                selector.clone(),
                30,
                City,
            ));
        }
    }
    for (index, declaration) in out.iter_mut().enumerate() {
        declaration.id = format!("stock.unit_rate.{index}");
    }
    out
}
