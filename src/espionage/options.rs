//! External choices derived exclusively from the observer's immutable knowledge.
use super::*;
use crate::action_space::{ActionFamily, Availability, Family};

pub fn action_options(_rules: &Ruleset, o: &crate::visibility::Observation) -> Vec<Family> {
    if !o.player.alive || o.player.kind != PlayerKind::Major {
        return vec![];
    }
    // Index observer-known city hosts once, with current visible/owned facts taking precedence.
    let mut hosts: BTreeMap<_, _> = o
        .known_tiles
        .values()
        .filter_map(|p| p.city.map(|city| (city, p.owner)))
        .collect();
    hosts.extend(o.cities.iter().map(|(city, c)| (*city, Some(c.owner))));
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
        let assessment = assessment::Assessment::observed(o, spy, &hosts);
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
                o.espionage
                    .travel_quotes
                    .get(&spy)
                    .into_iter()
                    .flat_map(|quotes| quotes.keys().copied())
                    .map(|city| Command::Travel { spy, city })
                    .collect(),
                true,
                vec![],
            );
        }
        if let MissionState::Ready { city, owner } = s.status {
            let mut starts = Vec::new();
            for definition in MISSIONS {
                // Enumerate the definition's target shape; the assessment owns permission.
                let candidates = std::iter::once(None)
                    .filter(|_| definition.district.is_none())
                    .chain(
                        o.owned_districts
                            .iter()
                            .filter(|(_, d)| {
                                definition.mission == Mission::Counterspy && d.city == city
                            })
                            .map(|(id, _)| Some(*id)),
                    )
                    .chain(
                        s.intel
                            .iter()
                            .filter(|d| definition.district == Some(d.kind.as_str()))
                            .map(|d| Some(d.district)),
                    );
                for district in candidates {
                    if assessment.start(definition.mission, district).is_ok() {
                        starts.push(Command::Start {
                            spy,
                            mission: definition.mission,
                            district,
                        });
                    }
                }
            }
            add(starts, owner != o.player_id, vec![]);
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
