//! World-to-domain adapter. Resolves ownership, source instances and neutral
//! runtime facts; all unit selection and rate arithmetic live in the kernel.
use super::*;
use crate::{
    congress::{Resolution, Side, Target as CongressTarget},
    culture::{EmpireBonusKind, WorkKind},
    diplomacy::{CityStateCategory, GovernorKind, allied_common_war},
    environment::Dedication,
    ids::{CityId, PlayerId},
    model::{Game, OwnerRosterUnit, UnitFormation, UnitOrder},
    production::WorkRate,
};
use std::{cell::OnceCell, collections::BTreeMap};

pub fn unit_production_rate(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: &str,
    base: i32,
) -> i32 {
    unit_order_production_rate(rules, game, city, &UnitOrder::from(key), base)
}

/// A deterministic explanation of the exact calculator used by the live query
/// and EndTurn accrual. It does not mutate state or select policy decisions.
pub fn unit_production_breakdown(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: &str,
    base: i32,
) -> Option<ProductionRate> {
    unit_order_production_breakdown(rules, game, city, &UnitOrder::from(key), base)
}

pub fn unit_order_production_rate(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    order: &UnitOrder,
    base: i32,
) -> i32 {
    unit_production_total(rules, game, city, order.as_str(), order.formation, None)
        .map_or(0, |total| rate(rules, &total).quote(base))
}

pub(crate) fn unit_order_production_percent(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    order: &UnitOrder,
) -> Option<i64> {
    unit_production_total(rules, game, city, order.as_str(), order.formation, None)
        .map(|total| total.percent)
}

pub(crate) fn unit_order_stock_factor(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    order: &UnitOrder,
) -> Option<i64> {
    unit_production_total(rules, game, city, order.as_str(), order.formation, None)
        .map(|total| total.stock_factor())
}

fn rate(rules: &Ruleset, total: &RateTotal) -> WorkRate {
    if rules.id == crate::content::STOCK_RULESET_ID {
        WorkRate::Stock(total.stock_factor())
    } else {
        WorkRate::Authored(total.percent)
    }
}

pub fn unit_order_production_breakdown(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    order: &UnitOrder,
    base: i32,
) -> Option<ProductionRate> {
    let mut contributions = Vec::new();
    let total = unit_production_total(
        rules,
        game,
        city,
        order.as_str(),
        order.formation,
        Some(&mut contributions),
    )?;
    let mut breakdown = ProductionRate::from_total(base, total.percent, contributions);
    breakdown.amount = rate(rules, &total).quote(base);
    Some(breakdown)
}

fn unit_production_total(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: &str,
    formation: UnitFormation,
    contributions: Option<&mut Vec<ProductionContribution>>,
) -> Option<RateTotal> {
    use ProductionFactKind as Fact;
    use ProductionRuleSource as Source;
    let c = game.cities.get(city)?;
    let player = game.players.get(c.owner)?;
    let unit = rules.units.get(key)?;
    let mut activated = Vec::new();
    // Each source key records whether any matching rule can use it empire-wide.
    let mut district_sources = BTreeMap::new();
    let mut building_sources = BTreeMap::new();
    for rule in &rules.unit_production_rules {
        let (sources, source_key) = match &rule.source {
            Source::District(kind) => (&mut district_sources, kind),
            Source::Building(kind) => (&mut building_sources, kind),
            _ => continue,
        };
        if rule.percent != 0 && rule.selector.matches(key, unit) {
            *sources.entry(source_key.as_str()).or_default() |=
                rule.scope == ProductionScope::Empire;
        }
    }
    let has_empire_sources = district_sources
        .values()
        .chain(building_sources.values())
        .any(|&empire| empire);
    let has_city_sources = !district_sources.is_empty() || !building_sources.is_empty();
    for (source_id, source_city) in game.cities.iter().filter(|(_, candidate)| {
        candidate.owner == c.owner
            && (has_empire_sources || has_city_sources && candidate.plot == c.plot)
    }) {
        let local = source_city.plot == c.plot;
        for district in source_city
            .districts
            .iter()
            .filter_map(|id| game.districts.get(*id))
            .filter(|d| {
                district_sources
                    .get(d.kind.as_str())
                    .is_some_and(|&empire| local || empire)
                    && crate::production::district_operational(d)
            })
        {
            // Districts of the same kind on the same city plot count once,
            // including duplicates in synthetic worlds.
            if !activated.iter().any(|a: &ActivatedSource| {
                a.city_plot == source_city.plot
                    && matches!(&a.source, Source::District(kind) if kind == district.kind.as_str())
            }) {
                activated.push(ActivatedSource {
                    source: Source::District(district.kind.to_string()),
                    city_plot: source_city.plot,
                    quantity: 1,
                });
            }
        }
        // Match building families and pillaged-building state through the shared
        // physical-building query, without looking up any stock effect table.
        for (&building, &empire) in &building_sources {
            if (local || empire)
                && crate::ordinary_content::has_building(rules, game, source_id, building)
            {
                activated.push(ActivatedSource {
                    source: Source::Building(building.into()),
                    city_plot: source_city.plot,
                    quantity: 1,
                });
            }
        }
    }
    for (wonder, id) in game.world.operational_wonders() {
        if let Some(source_city) = game.cities.get(*id).filter(|city| city.owner == c.owner) {
            activated.push(ActivatedSource {
                source: Source::Wonder(wonder.as_str().to_owned()),
                city_plot: source_city.plot,
                quantity: 1,
            });
        }
    }
    if game.systems.culture.corporations.enabled {
        for plot in c.territory.iter().filter_map(|id| game.board.get(*id)) {
            if let Some(improvement) = plot.improvement.as_ref().filter(|i| !i.pillaged)
                && let Some(resource) = plot.resource.as_deref()
            {
                let source = match improvement.kind.as_str() {
                    "industry" => Some(Source::Industry(resource.to_owned())),
                    "corporation" => Some(Source::Corporation(resource.to_owned())),
                    _ => None,
                };
                if let Some(source) = source {
                    activated.push(ActivatedSource {
                        source,
                        city_plot: c.plot,
                        quantity: 1,
                    });
                }
            }
        }
        for (index, work) in game.systems.culture.works.iter().enumerate() {
            let index = index as u32;
            if work.location.city() == Some(city)
                && work.kind == WorkKind::Product
                && !game.systems.culture.destroyed_works.contains(&index)
                && let Some(resource) = game
                    .systems
                    .culture
                    .corporations
                    .product_resources
                    .get(&index)
            {
                activated.push(ActivatedSource {
                    source: Source::Product(resource.clone()),
                    city_plot: c.plot,
                    quantity: 1,
                });
            }
        }
    }
    let mut penalty_enactments = 0;
    let mut boost_enactments = 0;
    // Stock formation costs already include Mercenary Companies.
    if formation == UnitFormation::Single
        || !crate::formation_production::pricing::uses_stock_formations(rules, unit)
    {
        for enactment in &game.systems.congress.active {
            if enactment.expires > game.turn
                && enactment.resolution == Resolution::MercenaryCompanies
                && matches!(&enactment.target, CongressTarget::Currency(key) if key == "production")
            {
                match enactment.side {
                    Side::A => penalty_enactments += 1,
                    Side::B => boost_enactments += 1,
                }
            }
        }
    }
    let facts = [
        ProductionFact {
            kind: Fact::TrainingFormation,
            value: i32::from(formation != UnitFormation::Single),
        },
        ProductionFact {
            kind: Fact::TimedProductionGrantActive,
            value: i32::from(
                game.systems
                    .civilization
                    .players
                    .get(&c.owner)
                    .is_some_and(|s| s.bonus_until > game.turn),
            ),
        },
        ProductionFact {
            kind: Fact::CaptureProductionWindow,
            value: i32::from(
                game.systems
                    .ordinary_content
                    .capture_production_until
                    .get(&c.owner)
                    .is_some_and(|until| *until > game.turn),
            ),
        },
        ProductionFact {
            kind: Fact::IbrahimEstablished,
            value: i32::from(crate::diplomacy::governor_has(
                game,
                city,
                GovernorKind::Ibrahim,
                None,
            )),
        },
        ProductionFact {
            kind: Fact::GoldenToArms,
            value: i32::from(crate::environment::golden_dedication(
                game,
                c.owner,
                Dedication::ToArms,
            )),
        },
        ProductionFact {
            kind: Fact::MercenaryProductionPenaltyEnactments,
            value: penalty_enactments,
        },
        ProductionFact {
            kind: Fact::MercenaryProductionBoostEnactments,
            value: boost_enactments,
        },
        ProductionFact {
            kind: Fact::AlliedCommonWar,
            value: i32::from(allied_common_war(game, c.owner)),
        },
        ProductionFact {
            kind: Fact::PersistentMilitaryProductionGrant,
            value: crate::culture::empire_bonus(game, c.owner, EmpireBonusKind::MilitaryProduction),
        },
        ProductionFact {
            kind: Fact::PersistentNavalRangedProductionGrant,
            value: crate::culture::empire_bonus(
                game,
                c.owner,
                EmpireBonusKind::NavalRangedProduction,
            ),
        },
        ProductionFact {
            kind: Fact::PersistentNavalRaiderProductionGrant,
            value: crate::culture::empire_bonus(
                game,
                c.owner,
                EmpireBonusKind::NavalRaiderProduction,
            ),
        },
    ];
    let modifiers = crate::query::modifiers(rules, game, c.owner, Some(c));
    let mut modifier_context = crate::query::city_context(game, c);
    modifier_context.unit_class = Some(crate::query::class_key(unit.class));
    let eligible_policies = crate::ordinary_content::active_policy_keys(rules, game, c.owner)
        .cloned()
        .collect();
    let context = ProductionContext {
        rules,
        player,
        eligible_policies: &eligible_policies,
        city: c,
        unit_key: key,
        unit,
        activated: &activated,
        facts: &facts,
        modifiers: &modifiers,
        modifier_context,
    };
    // Rank envoys only if an eligible effect asks for one of these thresholds.
    let militaristic_suzerains = OnceCell::new();
    let live_suzerainties = crate::modifier::LiveSuzerainties::new(game, c.owner);
    let fact = |kind| {
        let threshold = match kind {
            Fact::MilitaristicSuzerains => 1,
            Fact::MultipleMilitaristicSuzerains => 2,
            Fact::LiveSuzerainties(category) => {
                let count = live_suzerainties.count(category);
                return i32::try_from(count).unwrap_or(i32::MAX);
            }
            Fact::FewerThanTenCombatUnits => {
                return i32::from(fewer_than_ten_combat_units(rules, game, c.owner));
            }
            _ => return context.fact(kind),
        };
        let count = militaristic_suzerains.get_or_init(|| {
            crate::ordinary_content::legacy_suzerain_count(
                game,
                c.owner,
                CityStateCategory::Militaristic,
            )
        });
        i32::from(*count >= threshold)
    };
    Some(total_percent(&context, fact, contributions))
}

fn fewer_than_ten_combat_units(rules: &Ruleset, game: &Game, owner: PlayerId) -> bool {
    game.units
        .owner_roster(owner)
        .map(|(_, unit)| unit)
        .filter(|unit| {
            let Some(definition) = rules.units.get_kind(unit.kind()) else {
                return false;
            };
            let melee = match unit {
                OwnerRosterUnit::Placed(unit, None) if unit.owner == owner && unit.hp > 0 => {
                    crate::query::unit_base_melee_defense(game, unit, definition)
                }
                OwnerRosterUnit::Unplaced(unit, false) if unit.owner == owner => {
                    if definition.class == UnitClass::Religious {
                        0
                    } else {
                        crate::diplomacy::live_unit_melee(game, &unit.kind, owner, definition.melee)
                    }
                }
                _ => return false,
            };
            melee > 0 || definition.ranged > 0 || definition.bombard > 0
        })
        .take(10)
        .count()
        < 10
}
