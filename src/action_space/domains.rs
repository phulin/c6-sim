//! Adjacent navigation, founding, and bounded era reward placement.
use super::*;
use crate::{
    model::{PlayerKind, Terrain},
    query::movement,
    rules::{Domain, Ruleset, UnitClass},
    visibility::Observation,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn add_navigation(out: &mut ActionSpace, rules: &Ruleset, o: &Observation) {
    let geometry = crate::hex::HexGeometry::new(o.width, o.height, o.wrap_x);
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
        if u.owner != o.player_id
            || u.hp <= 0
            || !crate::unit_orders::has_route_domain(rules, u)
            || o.domains
                .tactics
                .as_ref()
                .is_some_and(|t| t.liberation.contains_key(id))
        {
            continue;
        }
        let Some(def) = rules.units.get(u.kind.as_str()) else {
            continue;
        };
        let Some(capabilities) = o.unit_movement.get(id) else {
            super::observe::missing(
                out,
                ActionDomain::Navigation,
                "Owned movement capabilities were not requested",
            );
            continue;
        };
        let group = o.domains.tactics.as_ref().and_then(|t| {
            crate::tactics::escort_group_from(&t.units, *id)
                .ok()
                .flatten()
        });
        let formation_can_move = group.is_none_or(|group| {
            group
                .members()
                .all(|peer| own_unit(peer).is_none_or(|unit| unit.plot == u.plot))
        });
        // Local endpoint suggestions require only a two-ring geometry lookup.
        // Route search runs on demand for the chosen unit and destination.
        if let Some(geometry) = geometry
            && formation_can_move
        {
            let mut neighbor_buffer = [PlotId(0); 6];
            let neighbors = geometry.neighbors_into(u.plot, &mut neighbor_buffer);
            let mut destinations: BTreeSet<_> = neighbors
                .iter()
                .copied()
                .chain(neighbors.iter().flat_map(|&plot| {
                    let mut adjacent = [PlotId(0); 6];
                    let len = geometry.neighbors_into(plot, &mut adjacent).len();
                    adjacent.into_iter().take(len)
                }))
                .filter(|&plot| {
                    plot != u.plot
                        && o.visible.contains(&plot)
                        && o.known_tiles.get(&plot).is_some_and(|tile| {
                            (tile.city.is_none() || tile.owner == Some(o.player_id))
                                && (crate::query::terrain_entry_allowed_with_passage(
                                    capabilities,
                                    tile,
                                    def.domain == Domain::Sea
                                        && crate::canals::observed_naval_passage(rules, o, plot),
                                ) || def.domain == Domain::Land
                                    && crate::bridges::observed_deck(rules, o, plot))
                        })
                })
                .collect();
            // Keep the operation's endpoint available as a finite choice even
            // when the compatibility API samples the local route suggestions.
            let escort = o
                .domains
                .npc
                .as_ref()
                .and_then(|npc| npc.captive_escort_destinations.get(id))
                .copied();
            if let Some(destination) = escort {
                destinations.remove(&destination);
            }
            for destinations in std::iter::once(destinations.into_iter().collect::<Vec<_>>())
                .chain(escort.map(|destination| vec![destination]))
                .filter(|destinations| !destinations.is_empty())
            {
                out.push(
                    ActionFamily::MoveTo(NavigationOptions {
                        unit: *id,
                        destinations,
                    }),
                    Availability::Conditional {
                        reason: "Move To may stop if the route is obstructed".into(),
                    },
                    vec![],
                );
            }
        }
        if u.movement.is_empty() {
            continue;
        }
        if let Some(geometry) = geometry
            && formation_can_move
            && let Some(observed_unit) = own_unit(*id)
        {
            let destinations =
                movement::observed_destinations_for(o, *id, observed_unit.plot, geometry)
                    .into_iter()
                    .filter(|plot| {
                        let occupants = occupants.get(plot).into_iter().flatten().copied();
                        let can_enter = |member, unit| {
                            movement::observed_member_can_enter(
                                rules,
                                o,
                                member,
                                unit,
                                *plot,
                                occupants.clone(),
                            )
                        };
                        can_enter(*id, u)
                            && group.is_none_or(|group| {
                                group.members().all(|peer| {
                                    own_unit(peer).is_none_or(|unit| can_enter(peer, unit))
                                })
                            })
                            && movement::observed_affordability_for(
                                rules,
                                o,
                                (*id, observed_unit),
                                *plot,
                                geometry,
                                own_unit,
                            ) != movement::Affordability::Unaffordable
                    })
                    .collect::<Vec<_>>();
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
