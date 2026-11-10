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
        if let MissionState::EscapeChoice { city, .. } = s.status {
            let mut routes = vec![EscapeRoute::Foot, EscapeRoute::Vehicle];
            if o.player.technologies.contains("flight") {
                routes.push(EscapeRoute::Air);
            }
            let city_plot = o
                .cities
                .iter()
                .find(|(id, _)| *id == city)
                .map(|(_, c)| c.plot)
                .or_else(|| {
                    o.known_tiles
                        .iter()
                        .find(|(_, p)| p.city == Some(city))
                        .map(|(id, _)| *id)
                });
            let known_coast = city_plot.is_some_and(|plot| {
                crate::action_space::neighbors(o, plot).iter().any(|p| {
                    o.known_tiles
                        .get(p)
                        .is_some_and(|p| matches!(p.terrain, Terrain::Coast | Terrain::Ocean))
                })
            });
            if known_coast {
                routes.push(EscapeRoute::Boat);
            } else if city_plot.is_none_or(|plot| {
                crate::action_space::neighbors(o, plot)
                    .iter()
                    .any(|p| !o.known_tiles.contains_key(p))
            }) {
                add(
                    vec![Command::Escape {
                        spy,
                        route: EscapeRoute::Boat,
                    }],
                    true,
                    vec![crate::engine::Obligation::SpyEscape(spy)],
                );
            }
            add(
                routes
                    .into_iter()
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
                    PROMOTIONS
                        .into_iter()
                        .filter(|p| !s.promotions.contains(p))
                        .map(|promotion| Command::Promote { spy, promotion })
                        .collect(),
                    false,
                    vec![],
                );
            }
            add(
                o.cities
                    .iter()
                    .map(|(city, _)| *city)
                    .chain(o.known_tiles.values().filter_map(|p| p.city))
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .map(|city| Command::Travel { spy, city })
                    .collect(),
                true,
                vec![],
            );
        }
        if let MissionState::Ready { city, owner } = s.status {
            if owner == o.player_id {
                add(
                    o.owned_districts
                        .iter()
                        .filter(|(_, d)| {
                            d.city == city && crate::production::district_operational(d)
                        })
                        .map(|(district, _)| Command::Start {
                            spy,
                            mission: Mission::Counterspy,
                            district: Some(*district),
                        })
                        .collect(),
                    false,
                    vec![],
                );
            } else {
                let mut starts = Vec::new();
                for definition in MISSIONS {
                    if definition.mission == Mission::Counterspy {
                        continue;
                    }
                    if let Some(kind) = definition.district {
                        starts.extend(s.intel.iter().filter(|i| i.kind == kind).map(|i| {
                            Command::Start {
                                spy,
                                mission: definition.mission,
                                district: Some(i.district),
                            }
                        }));
                    } else {
                        starts.push(Command::Start {
                            spy,
                            mission: definition.mission,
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
