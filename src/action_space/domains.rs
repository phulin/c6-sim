//! Small view-only domain adapters. Unknown targets retain conditional availability.
use super::*;
use crate::visibility::Observation;

pub(super) fn add_espionage(out: &mut ActionSpace, o: &Observation) {
    use crate::espionage::{Command as C, EscapeRoute as E, MissionState as M};
    if !o.player.alive || o.player.kind != crate::model::PlayerKind::Major {
        return;
    }
    for (&spy, s) in &o.espionage.agents {
        if s.owner != o.player_id {
            continue;
        }
        if matches!(s.status, M::EscapeChoice { .. }) {
            let mut choices = vec![
                C::Escape {
                    spy,
                    route: E::Foot,
                },
                C::Escape {
                    spy,
                    route: E::Vehicle,
                },
            ];
            if o.player.technologies.contains("flight") {
                choices.push(C::Escape { spy, route: E::Air });
            }
            if let M::EscapeChoice { city, .. } = s.status
                && o.cities
                    .iter()
                    .find(|(id, _)| *id == city)
                    .is_some_and(|(_, c)| {
                        super::observe::neighbors(o, c.plot).iter().any(|p| {
                            o.known_tiles.get(p).is_some_and(|p| {
                                matches!(
                                    p.terrain,
                                    crate::model::Terrain::Coast | crate::model::Terrain::Ocean
                                )
                            })
                        })
                    })
            {
                choices.push(C::Escape {
                    spy,
                    route: E::Boat,
                });
            }
            out.push(
                ActionFamily::Espionage(choices),
                Availability::Known,
                vec![crate::engine::Obligation::SpyEscape(spy)],
            );
        }
        if !matches!(s.status, M::Captured { .. } | M::EscapeChoice { .. }) {
            out.push(
                ActionFamily::Espionage(vec![C::Recall { spy }]),
                Availability::Known,
                vec![],
            );
        }
        if matches!(s.status, M::Home | M::Ready { .. }) {
            if s.promotion_pending && s.promotions.len() < 3 {
                let choices = crate::espionage::PROMOTIONS
                    .into_iter()
                    .filter(|p| !s.promotions.contains(p))
                    .map(|promotion| C::Promote { spy, promotion })
                    .collect();
                out.push(
                    ActionFamily::Espionage(choices),
                    Availability::Known,
                    vec![],
                );
            }
            let travel = o
                .cities
                .iter()
                .map(|(city, _)| C::Travel { spy, city: *city })
                .collect();
            out.push(
                ActionFamily::Espionage(travel),
                Availability::Conditional {
                    reason: "Target diplomatic status or continued control must be established"
                        .into(),
                },
                vec![],
            );
        }
        if let M::Ready { owner, .. } = s.status
            && owner != o.player_id
        {
            let mut starts = Vec::new();
            for d in crate::espionage::MISSIONS {
                if d.mission == crate::espionage::Mission::Counterspy {
                    continue;
                }
                if let Some(kind) = d.district {
                    for intel in &s.intel {
                        if intel.kind == kind {
                            starts.push(C::Start {
                                spy,
                                mission: d.mission,
                                district: Some(intel.district),
                            });
                        }
                    }
                } else {
                    starts.push(C::Start {
                        spy,
                        mission: d.mission,
                        district: None,
                    });
                }
            }
            out.push(
                ActionFamily::Espionage(starts),
                Availability::Conditional {
                    reason: "Established target's continued ownership is not necessarily visible"
                        .into(),
                },
                vec![],
            );
        }
    }
    if !o.espionage.prisoners.is_empty() {
        out.push(
            ActionFamily::Espionage(
                o.espionage
                    .prisoners
                    .keys()
                    .map(|spy| C::Release { spy: *spy })
                    .collect(),
            ),
            Availability::Known,
            vec![],
        );
    }
}
