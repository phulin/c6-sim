//! External choices derived exclusively from the observer's immutable knowledge.
use super::*;
use crate::action_space::{ActionFamily, Availability, Family};

pub fn action_options(_rules: &Ruleset, o: &crate::visibility::Observation) -> Vec<Family> {
    if !o.player.alive || o.player.kind != PlayerKind::Major {
        return vec![];
    }
    let mut out = Vec::new();
    let mut add = |commands: Vec<Command>,
                   conditional: bool,
                   resolves: Vec<crate::engine::Obligation>| {
        if !commands.is_empty() {
            out.push(Family {
                choices: ActionFamily::Espionage(commands),
                availability: if conditional { Availability::Conditional { reason: "Mission depends on continued target control and undisclosed defenses or inventory".into() } } else { Availability::Known },
                resolves,
            });
        }
    };
    // A newly produced spy can be assigned before its first upkeep registration.
    let ids: BTreeSet<_> = o
        .units
        .iter()
        .filter(|(_, u)| u.owner == o.player_id && u.kind == "spy")
        .map(|(id, _)| *id)
        .chain(o.espionage.agents.keys().copied())
        .collect();
    for spy in ids {
        let fresh_spy = fresh(o.player_id);
        let s = o.espionage.agents.get(&spy).unwrap_or(&fresh_spy);
        if s.owner != o.player_id {
            continue;
        }
        if matches!(s.status, MissionState::EscapeChoice { .. }) {
            add(
                [
                    EscapeRoute::Foot,
                    EscapeRoute::Vehicle,
                    EscapeRoute::Boat,
                    EscapeRoute::Air,
                ]
                .into_iter()
                .filter(|route| {
                    route
                        .district()
                        .is_none_or(|kind| s.intel.iter().any(|d| d.kind == kind))
                })
                .map(|route| Command::Escape { spy, route })
                .collect(),
                false,
                vec![crate::engine::Obligation::SpyEscape(spy)],
            );
            continue;
        }
        if matches!(s.status, MissionState::Captured { .. }) {
            continue;
        }
        if o.espionage.agents.contains_key(&spy) {
            add(vec![Command::Recall { spy }], false, vec![]);
        }
        if matches!(s.status, MissionState::Home | MissionState::Ready { .. }) {
            if s.promotion_pending && s.promotions.len() < 3 {
                add(
                    promotion_choices(s, o.espionage.unrestricted_promotions)
                        .map(|promotion| Command::Promote { spy, promotion })
                        .collect(),
                    false,
                    vec![],
                );
            }
            add(
                o.cities
                    .iter()
                    .filter(|(_, c)| !o.espionage.barred_hosts.contains(&c.owner))
                    .map(|(city, _)| *city)
                    .chain(
                        o.known_tiles
                            .values()
                            .filter(|p| {
                                p.owner
                                    .is_none_or(|owner| !o.espionage.barred_hosts.contains(&owner))
                            })
                            .filter_map(|p| p.city),
                    )
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .map(|city| Command::Travel { spy, city })
                    .collect(),
                true,
                vec![],
            );
        }
        if let MissionState::Ready { city, owner } = s.status {
            let kind = o
                .known_players
                .get(&owner)
                .map_or(PlayerKind::Major, |p| p.kind);
            let active_here = |mission, district| {
                o.espionage.agents.values().any(|agent| {
                matches!(agent.status, MissionState::Active { city: host, mission: active, district: guarded, due, .. }
                    if host == city && active == mission && due > o.turn && (mission != Mission::Counterspy || guarded == district))
            })
            };
            if o.espionage.barred_hosts.contains(&owner) {
                continue;
            }
            if owner == o.player_id {
                if o.espionage
                    .prohibited_missions
                    .contains(&Mission::Counterspy)
                {
                    continue;
                }
                add(
                    std::iter::once(None)
                        .chain(
                            o.owned_districts
                                .iter()
                                .filter(|(_, d)| {
                                    d.city == city
                                        && d.kind != "city_center"
                                        && crate::production::district_operational(d)
                                })
                                .map(|(id, _)| Some(*id)),
                        )
                        .filter(|district| !active_here(Mission::Counterspy, *district))
                        .map(|district| Command::Start {
                            spy,
                            mission: Mission::Counterspy,
                            district,
                        })
                        .collect(),
                    false,
                    vec![],
                );
            } else {
                let relation = o
                    .domains
                    .diplomacy
                    .as_ref()
                    .and_then(|d| d.eligibility.peers.get(&owner));
                let own_suzerain = o.domains.diplomacy.as_ref().is_some_and(|d| {
                    d.governors_citystates.city_states.iter().any(|state| {
                        state.player == owner && state.known_suzerain == Some(o.player_id)
                    })
                });
                let mut starts = Vec::new();
                for definition in MISSIONS {
                    let mission = definition.mission;
                    if !host_allows_mission(o.player_id, owner, kind, mission)
                        || o.espionage.prohibited_missions.contains(&mission)
                        || mission == Mission::FomentUnrest
                            && relation.is_some_and(|p| p.relation.friendship)
                        || mission == Mission::FabricateScandal && own_suzerain
                        || active_here(mission, None)
                    {
                        continue;
                    }
                    if let Some(kind) = definition.district {
                        starts.extend(s.intel.iter().filter(|i| i.kind == kind).map(|i| {
                            Command::Start {
                                spy,
                                mission,
                                district: Some(i.district),
                            }
                        }));
                    } else {
                        starts.push(Command::Start {
                            spy,
                            mission,
                            district: None,
                        });
                    }
                }
                add(starts, true, vec![]);
            }
        }
    }
    add(
        o.espionage
            .prisoners
            .keys()
            .map(|spy| Command::Release { spy: *spy })
            .collect(),
        false,
        vec![],
    );
    out
}
