//! Adjacent navigation, founding, and bounded era reward placement.
use super::*;
use crate::{
    model::{PlayerKind, Terrain},
    query::movement,
    rules::{Ruleset, UnitClass},
    visibility::Observation,
};
use std::collections::BTreeMap;

pub(super) fn add_navigation(out: &mut ActionSpace, rules: &Ruleset, o: &Observation) {
    let mut units_by_id = BTreeMap::new();
    let mut occupants = BTreeMap::<_, Vec<_>>::new();
    for (id, view) in &o.units {
        units_by_id.entry(*id).or_insert(view);
        occupants.entry(view.plot).or_default().push((*id, view));
    }
    let own_unit = |id| {
        units_by_id
            .get(&id)
            .and_then(|view| view.owned.as_deref())
            .filter(|unit| unit.owner == o.player_id)
    };
    for (id, view) in &o.units {
        let Some(u) = &view.owned else {
            continue;
        };
        if u.owner != o.player_id || u.hp <= 0 || !crate::unit_orders::has_route_domain(rules, u) {
            continue;
        }
        let Some(def) = rules.units.get(u.kind.as_str()) else {
            continue;
        };
        if !o.unit_movement.contains_key(id) {
            super::observe::missing(
                out,
                ActionDomain::Navigation,
                "Owned movement capabilities were not requested",
            );
            continue;
        }
        let (destinations, suggestions) =
            movement::observed_navigation(rules, o, (*id, u), own_unit, |plot| {
                occupants.get(&plot).into_iter().flatten().copied()
            });
        if !suggestions.is_empty() {
            out.push(
                ActionFamily::MoveTo(NavigationOptions {
                    unit: *id,
                    destinations: suggestions,
                }),
                Availability::Conditional {
                    reason: "Move To may stop if the route is obstructed".into(),
                },
                vec![],
            );
        }
        if u.movement.is_empty() {
            continue;
        }
        if !destinations.is_empty() {
            out.push(
                ActionFamily::Navigation(NavigationOptions {
                    unit: *id,
                    destinations,
                }),
                Availability::Conditional {
                    reason: "Movement order resolution may reveal an obstruction or stop at inaccessible terrain".into(),
                },
                vec![],
            );
        }
        if def.can_found
            && (o.player.policies.is_empty() || o.domains.ordinary_content.is_some())
            && !o
                .player
                .policies
                .iter()
                .filter(|key| crate::ordinary_content::observed_policy_active(o, key))
                .filter_map(|key| rules.policies.get(key))
                .flat_map(|p| &p.effects)
                .any(|e| e == &crate::ordinary_content::PolicyEffect::NoSettlers)
            && o.player.kind == PlayerKind::Major
            && o.founding
                .get(id)
                .is_some_and(|fact| fact.allowed_at(u.plot))
        {
            out.push(
                ActionFamily::FoundCity(FoundCityOptions {
                    settler: *id,
                    name: NameConstraint {
                        max_bytes: 128,
                        excluded: vec![],
                    },
                    suggested_name: format!("City {}", o.player.cities.len() + 1),
                }),
                Availability::Known,
                vec![],
            );
        }
    }
}
pub(super) fn add_environment(out: &mut ActionSpace, rules: &Ruleset, o: &Observation) {
    if !o.player.alive || o.player.kind != PlayerKind::Major {
        return;
    }
    let Some(environment) = &o.domains.environment else {
        super::observe::missing(
            out,
            ActionDomain::Environment,
            "Owned era and reward context was not requested",
        );
        return;
    };
    if let Some(era) = &environment.era
        && era.pending_dedication
    {
        if !out
            .obligations
            .contains(&crate::engine::Obligation::Dedication)
        {
            out.obligations.push(crate::engine::Obligation::Dedication);
        }
        let choices = environment
            .available_dedications
            .iter()
            .filter(|d| !era.dedications.contains(d))
            .map(|d| crate::environment::Command::ChooseDedication { dedication: *d })
            .collect::<Vec<_>>();
        if !choices.is_empty() {
            out.push(
                ActionFamily::Environment(choices),
                Availability::Known,
                vec![crate::engine::Obligation::Dedication],
            );
        }
    }
    if let Some((_, capital)) = o
        .cities
        .iter()
        .find(|(id, _)| Some(*id) == o.player.capital)
    {
        for kind in &environment.pending_unit_rewards {
            if kind != "giant_death_robot" || !rules.units.contains_key(kind) {
                continue;
            }
            let mut plots = vec![capital.plot];
            plots.extend(neighbors(o, capital.plot));
            let commands = plots
                .into_iter()
                .filter(|p| {
                    o.known_tiles.get(p).is_none_or(|t| {
                        !matches!(
                            t.terrain,
                            Terrain::Coast | Terrain::Ocean | Terrain::Mountain
                        ) && t.owner.is_none_or(|owner| owner == o.player_id)
                    })
                })
                .filter(|p| {
                    !o.units.iter().any(|(_, u)| {
                        u.plot == *p
                            && (u.owner != o.player_id
                                || rules.units.get(&u.kind).is_some_and(|d| {
                                    !matches!(
                                        d.class,
                                        UnitClass::Civilian
                                            | UnitClass::Religious
                                            | UnitClass::Support
                                    )
                                }))
                    })
                })
                .map(|plot| crate::environment::Command::ClaimUnitReward {
                    kind: kind.clone(),
                    plot,
                })
                .collect::<Vec<_>>();
            if !commands.is_empty() {
                out.push(
                    ActionFamily::Environment(commands),
                    Availability::Conditional {
                        reason: "Reward placement may meet a concealed occupant".into(),
                    },
                    vec![],
                );
            }
        }
    }
}
