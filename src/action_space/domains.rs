//! Adjacent navigation, founding, and bounded era reward placement.
use super::*;
use crate::{
    model::{PlayerKind, Terrain, Unit},
    rules::{Domain, Ruleset, UnitClass},
    visibility::Observation,
};
use std::collections::BTreeSet;

pub(super) fn add_navigation(out: &mut ActionSpace, rules: &Ruleset, o: &Observation) {
    let active_traders: BTreeSet<_> = o
        .domains
        .trade
        .as_ref()
        .into_iter()
        .flat_map(|v| &v.routes)
        .map(|r| r.trader)
        .collect();
    for (id, view) in &o.units {
        let Some(u) = &view.owned else {
            continue;
        };
        if u.owner != o.player_id
            || u.hp <= 0
            || u.movement.is_empty()
            || u.kind == "spy"
            || active_traders.contains(id)
            || o.domains
                .tactics
                .as_ref()
                .is_some_and(|t| t.liberation.contains_key(id))
        {
            continue;
        }
        let Some(def) = rules.units.get(&u.kind) else {
            continue;
        };
        if def.domain == Domain::Air {
            continue;
        }
        if !o.unit_movement.contains_key(id) {
            super::observe::missing(
                out,
                ActionDomain::Navigation,
                "Owned movement capabilities were not requested",
            );
            continue;
        }
        let escort = o
            .domains
            .tactics
            .as_ref()
            .and_then(|t| t.units.get(id))
            .and_then(|facts| facts.escort)
            .and_then(|peer| {
                o.units
                    .iter()
                    .find(|(id, _)| *id == peer)
                    .and_then(|(_, view)| view.owned.as_ref())
                    .filter(|unit| unit.owner == o.player_id)
                    .map(|unit| (peer, unit))
            });
        let destinations = crate::query::movement::observed_destinations(o, *id)
            .into_iter()
            .filter(|plot| {
                observed_member_can_enter(rules, o, *id, u, *plot, &active_traders)
                    && escort.is_none_or(|(peer, unit)| {
                        observed_member_can_enter(rules, o, peer, unit, *plot, &active_traders)
                    })
                    && crate::query::movement::observed_affordability(rules, o, *id, *plot)
                        != crate::query::movement::Affordability::Unaffordable
            })
            .collect::<Vec<_>>();
        if !destinations.is_empty() {
            out.push(ActionFamily::Navigation(NavigationOptions{unit:*id,destinations}),Availability::Conditional{reason:"Movement order resolution may reveal an obstruction or stop at inaccessible terrain".into()},vec![]);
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
/// Missing destination facts keep the order conditional. Each member of an
/// escort pair must pass the same observed terrain and stacking checks.
fn observed_member_can_enter(
    rules: &Ruleset,
    o: &Observation,
    id: UnitId,
    unit: &Unit,
    plot: PlotId,
    active_traders: &BTreeSet<UnitId>,
) -> bool {
    if crate::cliffs::observed_blocked(rules, o, id, unit, plot) {
        return false;
    }
    let Some(tile) = o.known_tiles.get(&plot) else {
        return true;
    };
    if crate::fortifications::observed_protects(o, tile.owner.unwrap_or(unit.owner), plot)
        && tile.owner.is_some_and(|owner| owner != unit.owner)
    {
        return false;
    }
    if crate::bridges::deck_unit(rules, &unit.kind, unit.embarked)
        && !crate::query::is_water(tile)
        && crate::bridges::observed_deck(rules, o, unit.plot)
        && !crate::bridges::observed_land_edge(rules, o, unit.plot, plot)
    {
        return false;
    }
    if o.unit_movement.get(&id).is_some_and(|caps| {
        caps.domain == crate::rules::Domain::Sea
            && !crate::canals::observed_naval_edge(o, unit.plot, plot)
    }) {
        return false;
    }
    if o.unit_movement.get(&id).is_some_and(|caps| {
        !(caps.domain == crate::rules::Domain::Land
            && !unit.embarked
            && crate::bridges::observed_land_edge(rules, o, unit.plot, plot))
            && !crate::query::terrain_entry_allowed_with_passage(
                caps,
                tile,
                crate::canals::observed_naval_passage(rules, o, plot),
            )
    }) {
        return false;
    }
    if !o.visible.contains(&plot) {
        return true;
    }
    let Some(def) = rules.units.get(&unit.kind) else {
        return true;
    };
    !o.units.iter().any(|(other, v)| {
        let arriving_deck = crate::bridges::deck_unit(rules, &unit.kind, unit.embarked)
            && crate::bridges::observed_land_edge(rules, o, unit.plot, plot);
        if *other == id
            || v.plot != plot
            || crate::bridges::observed_deck(rules, o, plot)
                && arriving_deck != crate::bridges::deck_unit(rules, &v.kind, v.embarked)
        {
            return false;
        }
        if crate::query::stacking_layer(def.class) == 0
            && v.kind == "trader"
            && o.domains.trade.is_none()
        {
            return false;
        }
        !crate::tactics::hostile_entry_allowed_observed(rules, o, id, *other)
            && crate::query::entry_blocks(
                def.class,
                rules.units.get(&v.kind).map(|d| d.class),
                v.owner == o.player_id,
                active_traders.contains(other),
                v.kind == "spy",
            )
    }) && !o
        .geography
        .wonders
        .values()
        .any(|w| w.tiles.contains(&plot) && !crate::geography::definition(w.kind).passable)
        && !o
            .cities
            .iter()
            .any(|(_, city)| city.plot == plot && city.owner != o.player_id)
        && crate::query::movement::observed_territorial_entry_allowed(
            rules, o, id, unit, tile.owner,
        )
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
