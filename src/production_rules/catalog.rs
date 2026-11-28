//! Stock authoring compiler. Called once by the stock Ruleset builder; never by
//! evaluation. Serialized declarations are the canonical unit-rate definitions.
use super::*;
use crate::civilization::{Ability, traits::Trait};
use crate::model::DistrictKind;
use crate::ordinary_content;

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
/// Compile stock authoring families to one unit-rate representation. Callers
/// editing an existing Ruleset change its declarations directly, without a global
/// content lookup or a hidden recompile on load/query.
pub fn compile(rules: &Ruleset) -> Vec<UnitProductionRule> {
    use ProductionFactKind as Fact;
    use ProductionRuleSource as Source;
    use ProductionScope::{City, Empire};
    let mut out = Vec::new();
    let mut formation = rule(
        Source::District(DistrictKind::Ikanda),
        UnitSelector::Domain(Domain::Land),
        25,
        City,
    );
    formation.requires = Some(Fact::TrainingFormation);
    out.push(formation);
    for building in ordinary_content::INFRASTRUCTURE {
        for effect in building.effects {
            if let ordinary_content::InfrastructureEffect::SettlerProduction(percent) = effect {
                out.push(rule(
                    Source::Building(building.key.into()),
                    UnitSelector::Key(UnitKind::Settler),
                    *percent,
                    City,
                ));
            }
        }
    }
    for (source, abilities) in rules
        .civilizations
        .iter()
        .map(|(k, d)| (Source::Civilization(k), &d.abilities))
        .chain(
            rules
                .leaders
                .iter()
                .map(|(k, d)| (Source::Leader(k), &d.abilities)),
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
                    UnitSelector::Key(UnitKind::MilitaryEngineer),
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
        Source::Building(crate::model::BuildingKind::NavigationSchool),
        UnitSelector::Domain(Domain::Sea),
        25,
        City,
    ));
    out.push(rule(
        Source::District(DistrictKind::Cothon),
        UnitSelector::Any(vec![
            UnitSelector::Key(UnitKind::Settler),
            UnitSelector::Domain(Domain::Sea),
        ]),
        50,
        City,
    ));
    out.push(rule(
        Source::Pantheon(crate::religion::BeliefId::GodOfTheForge),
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
                UnitKind::Builder,
                UnitKind::Settler,
                UnitKind::Trader,
                UnitKind::Missionary,
                UnitKind::Apostle,
                UnitKind::Inquisitor,
                UnitKind::Guru,
            ]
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
    mechanic(Fact::AlliedCommonWar, military(), 15, false);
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
            &[
                ResourceKind::Citrus,
                ResourceKind::Cotton,
                ResourceKind::Ivory,
                ResourceKind::Tobacco,
                ResourceKind::Whales,
            ][..],
            military(),
        ),
        (
            &[ResourceKind::Furs, ResourceKind::Olives][..],
            classes(vec![
                UnitClass::Civilian,
                UnitClass::Religious,
                UnitClass::Support,
            ]),
        ),
    ] {
        for resource in resources {
            out.push(rule(
                Source::Industry(*resource),
                selector.clone(),
                30,
                City,
            ));
            out.push(rule(
                Source::Corporation(*resource),
                selector.clone(),
                60,
                City,
            ));
            out.push(rule(Source::Product(*resource), selector.clone(), 30, City));
        }
    }
    for (index, declaration) in out.iter_mut().enumerate() {
        declaration.id = format!("stock.unit_rate.{index}");
    }
    out
}
