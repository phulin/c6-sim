use super::{Condition, Historical, Metric};
use crate::{
    ids::*,
    model::*,
    rules::{Domain, Ruleset, UnitClass},
};
use std::collections::BTreeSet;

/// Replacement identity follows actual content regardless of the current owner's civilization.
pub(super) fn base<'a>(rules: &'a Ruleset, mut key: &'a str) -> &'a str {
    let mut seen = BTreeSet::new();
    while seen.insert(key) {
        let Some(next) = rules
            .unique_content
            .get(key)
            .and_then(|d| d.replaces.as_deref())
        else {
            break;
        };
        key = next;
    }
    key
}
fn has_building(rules: &Ruleset, game: &Game, id: DistrictId, key: &str) -> bool {
    game.districts.get(id).is_some_and(|d| {
        crate::production::district_operational(d)
            && d.buildings.iter().any(|b| {
                base(rules, b) == key
                    && !game
                        .systems
                        .tactics
                        .pillaged_buildings
                        .get(&id)
                        .is_some_and(|s| s.contains(b))
            })
    })
}
fn count(rules: &Ruleset, game: &Game, actor: PlayerId, metric: &Metric) -> u32 {
    let Some(p) = game.players.get(actor) else {
        return 0;
    };
    let history = game.systems.research_boosts.players.get(&actor);
    let cities: Vec<_> = game
        .cities
        .iter()
        .filter(|(_, c)| c.owner == actor)
        .collect();
    let districts: Vec<_> = game
        .districts
        .iter()
        .filter(|(_, d)| {
            crate::production::district_operational(d)
                && game.cities.get(d.city).is_some_and(|c| c.owner == actor)
        })
        .collect();
    let units: Vec<_> = game
        .units
        .iter()
        .filter(|(_, u)| u.owner == actor)
        .collect();
    let plots: Vec<_> = game
        .board
        .plots
        .iter()
        .filter(|t| {
            t.owner == Some(actor)
                && !t.pillaged
                && t.improvement.as_ref().is_some_and(|i| !i.pillaged)
        })
        .collect();
    use Metric::*;
    match metric {
        Historical(h) => history
            .and_then(|s| s.counters.get(h))
            .copied()
            .unwrap_or(0),
        Victims(key) => history
            .map(|h| {
                h.victims_by_unit
                    .iter()
                    .filter(|(kind, _)| base(rules, kind) == *key)
                    .map(|(_, n)| *n)
                    .sum()
            })
            .unwrap_or(0),
        Kills(key) => history
            .map(|h| {
                h.kills_by_unit
                    .iter()
                    .filter(|(kind, _)| base(rules, kind) == *key)
                    .map(|(_, n)| *n)
                    .sum()
            })
            .unwrap_or(0),
        Units(key) => units
            .iter()
            .filter(|(_, u)| base(rules, &u.kind) == *key)
            .count() as u32,
        Buildings(key) => districts
            .iter()
            .filter(|(id, _)| has_building(rules, game, *id, key))
            .count() as u32,
        Districts(key) => districts
            .iter()
            .filter(|(_, d)| base(rules, &d.kind) == *key)
            .count() as u32,
        Improvements(key) => plots
            .iter()
            .filter(|t| {
                t.improvement
                    .as_ref()
                    .is_some_and(|i| base(rules, &i.kind) == *key)
            })
            .count() as u32,
        ImprovementResources(key) => plots
            .iter()
            .filter(|t| {
                t.resource.is_some()
                    && t.improvement
                        .as_ref()
                        .is_some_and(|i| base(rules, &i.kind) == *key)
            })
            .count() as u32,
        ResourceImproved(key) => plots
            .iter()
            .filter(|t| t.resource.as_deref() == Some(*key))
            .count() as u32,
        DistrictsTotal => districts.len() as u32,
        SpecialtyKinds => districts
            .iter()
            .filter(|(_, d)| rules.districts.get(&d.kind).is_some_and(|d| d.specialty))
            .map(|(_, d)| base(rules, &d.kind))
            .collect::<BTreeSet<_>>()
            .len() as u32,
        ImprovementsTotal => plots.len() as u32,
        LandCombatUnits => units
            .iter()
            .filter(|(_, u)| {
                rules.units.get(&u.kind).is_some_and(|d| {
                    d.domain == Domain::Land
                        && !matches!(
                            d.class,
                            UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
                        )
                })
            })
            .count() as u32,
        CityPopulation => cities.iter().map(|(_, c)| c.population).sum(),
        MaximumPopulation => cities.iter().map(|(_, c)| c.population).max().unwrap_or(0),
        MetMajors | MetCityStates => p
            .met
            .iter()
            .filter(|id| {
                game.players.get(**id).is_some_and(|q| {
                    q.kind
                        == if matches!(metric, MetMajors) {
                            PlayerKind::Major
                        } else {
                            PlayerKind::CityState
                        }
                })
            })
            .count() as u32,
        TradeRoutes => game
            .trade_routes
            .iter()
            .filter(|(_, r)| r.owner == actor)
            .count() as u32,
        ForeignTradeRoutes => game
            .trade_routes
            .iter()
            .filter(|(_, r)| {
                r.owner == actor
                    && game
                        .cities
                        .get(r.destination)
                        .is_some_and(|c| c.owner != actor)
            })
            .count() as u32,
        ReligionCities => p
            .religion
            .map(|religion| {
                game.cities
                    .iter()
                    .filter(|(_, c)| {
                        c.religion_followers
                            .get(&religion)
                            .is_some_and(|n| *n > c.population / 2)
                    })
                    .count() as u32
            })
            .unwrap_or(0),
        Corps | Armies => units
            .iter()
            .filter(|(id, _)| {
                crate::tactics::formation(game, *id) == if matches!(metric, Corps) { 2 } else { 3 }
            })
            .count() as u32,
        GreatPeople => game
            .systems
            .culture
            .people
            .iter()
            .filter(|person| person.owner == actor)
            .count() as u32,
        GreatPeopleClass(class) => game
            .systems
            .culture
            .people
            .iter()
            .filter(|person| {
                person.owner == actor
                    && crate::culture::roster()
                        .iter()
                        .any(|d| d.id == person.definition && d.class == *class)
            })
            .count() as u32,
        PowerPlants => districts
            .iter()
            .filter(|(id, _)| {
                ["coal_power_plant", "oil_power_plant", "nuclear_power_plant"]
                    .iter()
                    .any(|key| has_building(rules, game, *id, key))
            })
            .count() as u32,
        GovernmentSlots => rules
            .governments
            .get(&p.government)
            .map(|g| g.military_slots + g.economic_slots + g.diplomatic_slots + g.wildcard_slots)
            .unwrap_or(0),
        Artifacts => game
            .systems
            .culture
            .works
            .iter()
            .filter(|w| {
                game.cities
                    .get(w.location.city)
                    .is_some_and(|c| c.owner == actor)
                    && w.kind == crate::culture::WorkKind::Artifact
            })
            .count() as u32,
        Works => game
            .systems
            .culture
            .works
            .iter()
            .filter(|w| {
                game.cities
                    .get(w.location.city)
                    .is_some_and(|c| c.owner == actor)
            })
            .count() as u32,
        Parks => game
            .systems
            .culture
            .parks
            .iter()
            .filter(|park| game.cities.get(park.city).is_some_and(|c| c.owner == actor))
            .count() as u32,
        GovernmentTier => match p.government.as_str() {
            "chiefdom" => 0,
            "autocracy" | "oligarchy" | "classical_republic" => 1,
            "monarchy" | "theocracy" | "merchant_republic" => 2,
            "democracy" | "fascism" | "communism" => 3,
            "digital_democracy" | "synthetic_technocracy" | "corporate_libertarianism" => 4,
            _ => 0,
        },
        Policies => p.policies.len() as u32,
        ClassUnits(class) => units
            .iter()
            .filter(|(_, u)| rules.units.get(&u.kind).is_some_and(|d| d.class == *class))
            .count() as u32,
    }
}
pub(super) fn matches(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    condition: &Condition,
) -> bool {
    let Some(p) = game.players.get(actor) else {
        return false;
    };
    match condition {
        Condition::AtLeast(metric, n) => count(rules, game, actor, metric) >= *n,
        Condition::Technology(key) => p.technologies.contains(*key),
        Condition::Civic(key) => p.civics.contains(*key),
        Condition::Pantheon => p.pantheon.is_some(),
        Condition::Religion => p.religion.is_some(),
        Condition::Alliance => game.players.iter().any(|(other, _)| {
            other != actor
                && game
                    .diplomacy
                    .relation(actor, other)
                    .is_some_and(|r| r.alliance)
        }),
        Condition::WonderEraAtLeast(era) => {
            let h = game.systems.research_boosts.players.get(&actor);
            h.is_some_and(|h| {
                h.counters.iter().any(|(kind, n)| {
                    *n > 0
                        && match kind {
                            Historical::AncientWonderBuilt => *era <= Era::Ancient,
                            Historical::ClassicalWonderBuilt => *era <= Era::Classical,
                            Historical::MedievalWonderBuilt => *era <= Era::Medieval,
                            Historical::RenaissanceWonderBuilt => *era <= Era::Renaissance,
                            Historical::IndustrialWonderBuilt => *era <= Era::Industrial,
                            Historical::ModernWonderBuilt => *era <= Era::Modern,
                            Historical::AtomicWonderBuilt => *era <= Era::Atomic,
                            Historical::InformationWonderBuilt => *era <= Era::Information,
                            _ => false,
                        }
                })
            })
        }
        Condition::UniversityByMountain => game.districts.iter().any(|(id, d)| {
            game.cities.get(d.city).is_some_and(|c| c.owner == actor)
                && has_building(rules, game, id, "university")
                && game.board.neighbors(d.plot).iter().any(|p| {
                    game.board
                        .get(*p)
                        .is_some_and(|p| p.terrain == Terrain::Mountain)
                })
        }),
        Condition::ForeignContinentAirfield => game
            .systems
            .geography
            .foreign_airfields_built
            .contains(&actor),
        Condition::BreathtakingNeighborhood => game.districts.iter().any(|(_, d)| {
            crate::production::district_operational(d)
                && base(rules, &d.kind) == "neighborhood"
                && game.cities.get(d.city).is_some_and(|c| c.owner == actor)
                && crate::geography::appeal_value(game, d.plot) >= 4
        }),
        Condition::ThemedBuilding => game.cities.iter().any(|(id, c)| {
            c.owner == actor
                && ["art_museum", "archaeological_museum"]
                    .iter()
                    .any(|b| crate::culture::themed(game, id, b))
        }),
        Condition::All(items) => items.iter().all(|c| matches(rules, game, actor, c)),
        Condition::ExternalOnly(_) | Condition::Unavailable(_) => false,
    }
}
