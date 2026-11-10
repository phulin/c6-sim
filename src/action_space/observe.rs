use super::*;
use crate::rules::Ruleset;

/// Observation-only construction. No synthetic Game and no hidden truth probes.
/// Domain finite adapters must likewise preserve observation equivalence.
pub fn from_observation(rules: &Ruleset, o: &crate::visibility::Observation) -> ActionSpace {
    let mut out = ActionSpace::default();
    let conditional = || Availability::Conditional {
        reason: "Order outcome depends on unrevealed or stale target facts".into(),
    };
    for (id, view) in &o.units {
        let Some(unit) = view.owned.as_ref() else {
            continue;
        };
        if unit.owner != o.player_id || unit.movement <= 0 || unit.kind == "spy" {
            continue;
        }
        let Some(def) = rules.units.get(&unit.kind) else {
            continue;
        };
        if def.domain != crate::rules::Domain::Air {
            let destinations = neighbors(o, unit.plot);
            if !destinations.is_empty() {
                out.push(
                    ActionFamily::Navigation(NavigationOptions {
                        unit: *id,
                        destinations,
                    }),
                    conditional(),
                    Vec::new(),
                );
            }
        }
        if def.can_found {
            out.push(
                ActionFamily::FoundCity(FoundCityOptions {
                    settler: *id,
                    name: NameConstraint {
                        max_bytes: 128,
                        excluded: vec![],
                    },
                    suggested_name: format!("{} {}", o.player.name, o.player.cities.len() + 1),
                }),
                conditional(),
                Vec::new(),
            );
        }
    }
    if let Some(government) = rules.governments.get(&o.player.government) {
        let extra = crate::civilization::traits::extra_policy_slots(rules, &o.player);
        let mut slots = [
            government.military_slots + extra[0],
            government.economic_slots + extra[1],
            government.diplomatic_slots + extra[2],
            government.wildcard_slots + extra[3],
        ];
        if crate::civilization::traits::convert_military_slot(rules, &o.player) && slots[0] > 0 {
            slots[0] -= 1;
        }
        if crate::civilization::traits::convert_diplomatic_slots(rules, &o.player) {
            slots[3] += slots[2];
            slots[2] = 0;
        }
        let cards = rules
            .policies
            .iter()
            .filter(|(_, p)| crate::query::requirements_met(&o.player, &p.requirements))
            .map(|(key, p)| PolicyOption {
                key: key.clone(),
                slot: p.slot,
            })
            .collect();
        out.push(
            ActionFamily::PolicyLoadout(PolicyLoadoutOptions {
                slots,
                cards,
                current: o.player.policies.clone(),
            }),
            conditional(),
            Vec::new(),
        );
    }
    if let Some(religion) = &o.domains.religion {
        // Finite domain selections are already redacted by the religion adapter.
        // Founding products are lifted to a bounded-name lazy family below.
        let mut founding = std::collections::BTreeMap::<UnitId, ReligionFoundingOptions>::new();
        for command in &religion.legal_commands {
            if let crate::religion::Command::Found {
                prophet,
                city,
                name,
                additional_belief,
                follower,
            } = command
            {
                let f = founding
                    .entry(*prophet)
                    .or_insert_with(|| ReligionFoundingOptions {
                        prophet: *prophet,
                        cities: Vec::new(),
                        additional_beliefs: Vec::new(),
                        followers: Vec::new(),
                        name: NameConstraint {
                            max_bytes: 80,
                            excluded: religion
                                .religions
                                .iter()
                                .map(|(_, r)| r.name.clone())
                                .collect(),
                        },
                        suggested_name: name.clone(),
                    });
                if !f.cities.contains(city) {
                    f.cities.push(*city);
                }
                if !f.additional_beliefs.contains(additional_belief) {
                    f.additional_beliefs.push(additional_belief.clone());
                }
                if !f.followers.contains(follower) {
                    f.followers.push(follower.clone());
                }
            } else {
                out.push(
                    ActionFamily::Religion(vec![command.clone()]),
                    Availability::Known,
                    Vec::new(),
                );
            }
        }
        for f in founding.into_values() {
            out.push(ActionFamily::FoundReligion(f), conditional(), Vec::new());
        }
    }
    if let Some(tactics) = &o.domains.tactics {
        for (unit, choices) in &tactics.promotion_choices {
            let ready = o.player.alive
                && tactics.liberation.is_empty()
                && o.units
                    .iter()
                    .find(|(id, _)| id == unit)
                    .and_then(|(_, view)| view.owned.as_ref())
                    .is_some_and(|u| {
                        u.owner == o.player_id
                            && u.hp > 0
                            && u.movement > 0
                            && (u.experience
                                >= crate::tactics::experience_required(u.promotions.len())
                                || tactics.free_promotions.get(unit).copied().unwrap_or(0) > 0)
                    });
            if ready && !choices.is_empty() {
                out.push(
                    ActionFamily::Tactics(
                        choices
                            .iter()
                            .map(|promotion| crate::tactics::Command::Promote {
                                unit: *unit,
                                promotion: promotion.clone(),
                            })
                            .collect(),
                    ),
                    Availability::Known,
                    Vec::new(),
                );
            }
        }
        for unit in tactics.liberation.keys() {
            out.push(
                ActionFamily::Tactics(
                    [false, true]
                        .into_iter()
                        .map(|liberate| crate::tactics::Command::ResolveCivilian {
                            unit: *unit,
                            liberate,
                        })
                        .collect(),
                ),
                Availability::Known,
                vec![crate::engine::Obligation::Civilian(*unit)],
            );
        }
    }
    if let Some(environment) = &o.domains.environment
        && o.player.alive
        && o.player.kind == crate::model::PlayerKind::Major
        && let Some(era) = &environment.era
        && era.pending_dedication
    {
        out.obligations.push(crate::engine::Obligation::Dedication);
        let choices: Vec<_> = environment
            .available_dedications
            .iter()
            .filter(|dedication| !era.dedications.contains(dedication))
            .map(|dedication| crate::environment::Command::ChooseDedication {
                dedication: *dedication,
            })
            .collect();
        if !choices.is_empty() {
            out.push(
                ActionFamily::Environment(choices),
                Availability::Known,
                vec![crate::engine::Obligation::Dedication],
            );
        }
    }
    super::domains::add_espionage(&mut out, o);
    out
}
/// Neighbor IDs from public board dimensions; this never reads plot contents.
pub fn neighbors(o: &crate::visibility::Observation, plot: PlotId) -> Vec<PlotId> {
    crate::hex::HexGeometry::new(o.width, o.height, o.wrap_x)
        .map(|geometry| geometry.neighbors(plot))
        .unwrap_or_default()
}
/// Hex distance from public dimensions, with the same wrap semantics as Board.
pub fn distance(o: &crate::visibility::Observation, a: PlotId, b: PlotId) -> Option<u32> {
    crate::hex::HexGeometry::new(o.width, o.height, o.wrap_x)?.distance(a, b)
}
