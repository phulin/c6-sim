//! Civilization choices derived from owner facts and public observations.
use super::*;
use crate::{
    action_space::{ActionFamily, Availability, Family, distance, neighbors},
    visibility::Observation as PlayerObservation,
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Observation {
    /// The observer's Comandante identities; the global unused pool stays private.
    pub generals: BTreeMap<UnitId, Comandante>,
    pub visible_barbarians: BTreeSet<UnitId>,
    /// War is an own diplomatic fact, restricted here to already known owners.
    pub hostile_owners: BTreeSet<PlayerId>,
}

pub fn observe(g: &Game, actor: PlayerId) -> Observation {
    let Some(p) = g.players.get(actor) else {
        return Observation::default();
    };
    let known_owners: BTreeSet<_> = p
        .met
        .iter()
        .copied()
        .chain(p.known_plots.values().filter_map(|t| t.owner))
        .collect();
    Observation {
        generals: g
            .systems
            .civilization
            .generals
            .iter()
            .filter(|(id, _)| g.units.get(**id).is_some_and(|u| u.owner == actor))
            .map(|(id, general)| (*id, general.identity))
            .collect(),
        visible_barbarians: g
            .units
            .iter()
            .filter(|(_, u)| {
                p.visible.contains(&u.plot)
                    && g.players
                        .get(u.owner)
                        .is_some_and(|owner| owner.kind == PlayerKind::Barbarian)
            })
            .map(|(id, _)| id)
            .collect(),
        hostile_owners: known_owners
            .into_iter()
            .filter(|owner| crate::systems::is_at_war(g, actor, *owner))
            .collect(),
    }
}

fn empty(t: &Plot) -> bool {
    t.improvement.is_none() && t.city.is_none() && t.district.is_none() && t.wonder.is_none()
}
fn natural_wonder(o: &PlayerObservation, plot: PlotId) -> bool {
    o.geography
        .wonders
        .values()
        .any(|w| w.tiles.contains(&plot))
}
fn ancient_wonder(r: &Ruleset, kind: &str) -> bool {
    r.wonders.get(kind).is_some_and(|d| {
        d.requirements
            .technology
            .as_ref()
            .and_then(|key| r.technologies.get(key))
            .or_else(|| {
                d.requirements
                    .civic
                    .as_ref()
                    .and_then(|key| r.civics.get(key))
            })
            .is_none_or(|d| d.era <= Era::Classical)
    })
}

/// No Game reconstruction, hidden legality probes, or global entity enumeration.
pub fn action_options(r: &Ruleset, o: &PlayerObservation) -> Vec<Family> {
    let Some(view) = &o.domains.civilization else {
        return Vec::new();
    };
    if !o.player.alive {
        return Vec::new();
    }
    let mut known = Vec::new();
    let mut conditional = Vec::new();
    for (id, unit_view) in &o.units {
        let Some(u) = unit_view
            .owned
            .as_ref()
            .filter(|u| u.owner == o.player_id && u.hp > 0 && !u.movement.is_empty())
        else {
            continue;
        };
        if let Some(general) = view.generals.get(id) {
            if general.needs_target() {
                for (target, target_view) in &o.units {
                    if let Some(v) = target_view.owned.as_ref()
                        && v.owner == o.player_id
                        && distance(o, u.plot, v.plot).is_some_and(|d| d <= 2)
                        && r.units.get(&v.kind).is_some_and(|d| {
                            d.domain == Domain::Land
                                && d.melee > 0
                                && !matches!(
                                    d.class,
                                    UnitClass::Religious | UnitClass::Civilian | UnitClass::Support
                                )
                        })
                    {
                        known.push(Command::RetireGeneral {
                            unit: *id,
                            target: Some(*target),
                        });
                    }
                }
            } else {
                known.push(Command::RetireGeneral {
                    unit: *id,
                    target: None,
                });
            }
        }
        if has(r, &o.player, Trait::ThirtySixStratagems)
            && r.units
                .get(&u.kind)
                .is_some_and(|d| d.class == UnitClass::Melee)
            && o.units.iter().any(|(target, v)| {
                view.visible_barbarians.contains(target)
                    && distance(o, u.plot, v.plot).is_some_and(|d| d <= 1)
            })
        {
            known.push(Command::ConvertBarbarians { unit: *id });
        }
        if u.charges == 0 {
            continue;
        }
        if u.kind == "builder" {
            for (city, city_view) in &o.cities {
                let Some(c) = city_view.owned.as_ref().filter(|c| c.owner == o.player_id) else {
                    continue;
                };
                if !c.territory.contains(&u.plot) {
                    continue;
                }
                match &c.production {
                    Some(Production::District { .. }) if has(r, &o.player, Trait::FiveSuns) => {
                        known.push(Command::RushDistrict {
                            unit: *id,
                            city: *city,
                        });
                    }
                    Some(Production::Wonder { kind, .. })
                        if has(r, &o.player, Trait::MandateHeaven) && ancient_wonder(r, kind) =>
                    {
                        known.push(Command::RushWonder {
                            unit: *id,
                            city: *city,
                        });
                    }
                    _ => {}
                }
            }
            if let Some(t) = o.known_tiles.get(&u.plot)
                && crate::vegetation::planting(
                    r,
                    o.player_id,
                    &o.player,
                    u,
                    t,
                    t.resource.as_deref(),
                    o.domains
                        .planting_sites
                        .as_ref()
                        .is_some_and(|ids| ids.contains(id)),
                )
                .is_ok()
            {
                known.push(Command::PlantWoods { unit: *id });
            }
        }
        let candidates: Vec<(&str, PlotId)> = match u.kind.as_str() {
            "legion" => vec![("roman_fort", u.plot)],
            "toa" => vec![("pa", u.plot)],
            "nau" => vec![("feitoria", u.plot)],
            "builder"
                if has(r, &o.player, Trait::QhapaqNan)
                    && o.player.civics.contains("foreign_trade") =>
            {
                neighbors(o, u.plot)
                    .into_iter()
                    .map(|plot| ("qhapaq_nan", plot))
                    .collect()
            }
            _ => Vec::new(),
        };
        for (kind, plot) in candidates {
            let cmd = Command::CreateInfrastructure {
                unit: *id,
                kind: kind.into(),
                plot,
            };
            if natural_wonder(o, plot)
                || o.construction
                    .as_ref()
                    .is_some_and(|facts| facts.wonder_sites.contains_key(&plot))
            {
                continue;
            }
            if !o.visible.contains(&plot) {
                // Discovery preserves terrain, but occupancy/ownership can change
                // outside vision. Never treat a stale tile as currently empty.
                let possible = o.known_tiles.get(&plot).is_none_or(|t| match kind {
                    "qhapaq_nan" => t.terrain == Terrain::Mountain,
                    "feitoria" => t.terrain == Terrain::Coast,
                    _ => !matches!(
                        t.terrain,
                        Terrain::Mountain | Terrain::Coast | Terrain::Ocean
                    ),
                });
                if possible {
                    conditional.push(cmd);
                }
                continue;
            }
            let Some(t) = o.known_tiles.get(&plot) else {
                continue;
            };
            if !empty(t) {
                continue;
            }
            match kind {
                "roman_fort" | "pa"
                    if !matches!(
                        t.terrain,
                        Terrain::Mountain | Terrain::Coast | Terrain::Ocean
                    ) =>
                {
                    known.push(cmd)
                }
                "qhapaq_nan" if t.terrain == Terrain::Mountain => known.push(cmd),
                "feitoria"
                    if t.terrain == Terrain::Coast
                        && t.owner.is_some_and(|owner| {
                            owner != o.player_id && !view.hostile_owners.contains(&owner)
                        }) =>
                {
                    let adjacent = neighbors(o, plot);
                    if adjacent.iter().any(|id| {
                        o.visible.contains(id)
                            && o.known_tiles.get(id).is_some_and(|t| {
                                t.improvement.as_ref().is_some_and(|i| i.kind == "feitoria")
                            })
                    }) {
                        continue;
                    }
                    let has_resource = adjacent
                        .iter()
                        .any(|id| o.known_tiles.get(id).is_some_and(|t| t.resource.is_some()));
                    let has_land = adjacent.iter().any(|id| {
                        o.known_tiles.get(id).is_some_and(|t| {
                            !matches!(
                                t.terrain,
                                Terrain::Mountain | Terrain::Coast | Terrain::Ocean
                            )
                        })
                    });
                    let current = o.visible.contains(&plot)
                        && adjacent.iter().all(|id| o.visible.contains(id));
                    if current && has_resource && has_land {
                        known.push(cmd);
                    } else if !current {
                        conditional.push(cmd);
                    }
                }
                _ => {}
            }
        }
    }
    let mut families = Vec::new();
    for (commands, availability) in [
        (known, Availability::Known),
        (
            conditional,
            Availability::Conditional {
                reason: "Infrastructure depends on target facts outside current visibility".into(),
            },
        ),
    ] {
        if !commands.is_empty() {
            families.push(Family {
                availability,
                resolves: Vec::new(),
                choices: ActionFamily::Civilization(commands),
            });
        }
    }
    families
}
