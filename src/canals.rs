//! Bounded public-reference canal geometry and derived naval access.
//! This simulator profile accepts two openings, straight or a 60-degree bend,
//! with land on the remaining sides. Ordinary canals never join other canals.
use crate::{hex::HexGeometry, ids::*, model::*, rules::Ruleset, visibility::Observation};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanalPlan {
    /// Opposite neighbor pair, in Hex::DIRECTIONS order (0..3).
    pub axis: u8,
    /// One or two physical Canal district plots, sorted by plot ID.
    pub sides: [PlotId; 2],
    pub districts: Vec<CanalDistrictPlan>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanalDistrictPlan {
    pub plot: PlotId,
    pub kind: Key,
    pub ports: [PlotId; 2],
}

/// All geometrically valid two-port connections, with a full land bank on
/// each arc between them. Extra possible openings never create a junction:
/// the selected pair alone is part of the physical district.
/// None means some local terrain is undisclosed.
pub fn ordinary_port_pairs(
    geometry: HexGeometry,
    plot: PlotId,
    virtual_water: Option<PlotId>,
    tile: impl Fn(PlotId) -> Option<Plot>,
) -> Option<Vec<[PlotId; 2]>> {
    let center = tile(plot)?;
    if center.hills || crate::query::is_water(&center) || center.terrain == Terrain::Mountain {
        return Some(vec![]);
    }
    let h = geometry.hex(plot)?;
    let mut neighbors = Vec::new();
    for direction in 0..6 {
        let Some(id) = geometry.id_at(h.neighbor(direction)) else {
            return Some(vec![]);
        };
        let p = tile(id)?;
        let water = Some(id) == virtual_water || crate::query::is_water(&p);
        let opening = water || p.city.is_some();
        neighbors.push((id, water, opening));
    }
    let mut out = Vec::new();
    for a in 0..6 {
        for b in a + 1..6 {
            if !neighbors[a].2 || !neighbors[b].2 || !(neighbors[a].1 || neighbors[b].1) {
                continue;
            }
            if !(a + 1..b).any(|d| !neighbors[d].2) || !(b + 1..a + 6).any(|d| !neighbors[d % 6].2)
            {
                continue;
            }
            let mut ports = [neighbors[a].0, neighbors[b].0];
            ports.sort();
            if ports_valid(geometry, plot, ports) && !out.contains(&ports) {
                out.push(ports);
            }
        }
    }
    out.sort();
    Some(out)
}

pub fn ordinary_topology(
    geometry: HexGeometry,
    plot: PlotId,
    virtual_water: Option<PlotId>,
    tile: impl Fn(PlotId) -> Option<Plot>,
) -> Option<bool> {
    ordinary_port_pairs(geometry, plot, virtual_water, tile).map(|pairs| !pairs.is_empty())
}

/// Convenience only for callers whose fixture has exactly one connection.
pub fn ordinary_ports(
    geometry: HexGeometry,
    plot: PlotId,
    virtual_water: Option<PlotId>,
    tile: impl Fn(PlotId) -> Option<Plot>,
) -> Option<[PlotId; 2]> {
    let pairs = ordinary_port_pairs(geometry, plot, virtual_water, tile)?;
    (pairs.len() == 1).then(|| pairs[0])
}

pub fn ports_valid(geometry: HexGeometry, plot: PlotId, ports: [PlotId; 2]) -> bool {
    let Some(h) = geometry.hex(plot) else {
        return false;
    };
    if ports[0] >= ports[1] {
        return false;
    }
    let directions: Vec<_> = (0..6)
        .filter(|direction| {
            geometry
                .id_at(h.neighbor(*direction))
                .is_some_and(|id| ports.contains(&id))
        })
        .collect();
    directions.len() == 2 && (2..=4).contains(&(directions[1] - directions[0]))
}

pub fn is_canal(rules: &Ruleset, kind: &str) -> bool {
    rules.districts.get(kind).is_some_and(|d| d.naval_passage)
}
pub fn is_panama(rules: &Ruleset, kind: &str) -> bool {
    rules.wonders.get(kind).is_some_and(|w| {
        w.effects
            .contains(&crate::ordinary_content::WonderEffect::Canals)
    })
}

pub fn naval_passage(rules: &Ruleset, game: &Game, plot: PlotId) -> bool {
    let Some(p) = game.board.get(plot) else {
        return false;
    };
    p.district
        .and_then(|id| game.districts.get(id))
        .is_some_and(|d| {
            d.plot == plot && is_canal(rules, &d.kind) && crate::production::district_operational(d)
        })
        || p.wonder
            .as_ref()
            .is_some_and(|kind| is_panama(rules, kind) && game.world.wonders.contains_key(kind))
}

pub fn observed_naval_passage(rules: &Ruleset, o: &Observation, plot: PlotId) -> bool {
    disclosed_naval_passage(
        rules,
        o.known_tiles.get(&plot),
        o.visible.contains(&plot),
        |id| {
            o.owned_districts.iter().any(|(i, d)| {
                *i == id && is_canal(rules, &d.kind) && crate::production::district_operational(d)
            }) || o
                .domains
                .tactics
                .as_ref()
                .and_then(|t| t.visible_districts.get(&id))
                .is_some_and(|d| {
                    is_canal(rules, &d.kind)
                        && d.construction == crate::production::ConstructionStatus::Complete
                        && !d.pillaged
                })
        },
    )
}

pub(crate) fn disclosed_naval_passage(
    rules: &Ruleset,
    tile: Option<&Plot>,
    visible: bool,
    operational_canal: impl FnOnce(DistrictId) -> bool,
) -> bool {
    let Some(tile) = tile else {
        return false;
    };
    // Stale district identity cannot establish a current blockage. Execution
    // rechecks authoritative state and stops at a hidden obstruction.
    if !visible && tile.district.is_some() {
        return true;
    }
    tile.district.is_some_and(operational_canal)
        || tile
            .wonder
            .as_ref()
            .is_some_and(|kind| is_panama(rules, kind))
}

/// Install the already validated side footprint atomically with the wonder order.
pub(crate) fn place_sides(rules: &Ruleset, game: &mut Game, city: CityId, plan: &CanalPlan) {
    for side in &plan.districts {
        let id = game.insert_district(District {
            city,
            kind: (&side.kind).into(),
            plot: side.plot,
            layout: DistrictLayout::NavalPassage { ports: side.ports },
            construction: crate::production::ConstructionStatus::Placed,
            construction_cost: 0,
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(id);
        if game.board.get(side.plot).unwrap().feature != Some(crate::model::Feature::Floodplains) {
            crate::vegetation::set_feature(game, side.plot, None);
        }
        let tile = game.board.get_mut(side.plot).unwrap();
        tile.district = Some(id);
        tile.improvement = None;
        if tile.resource.as_ref().is_some_and(|key| {
            rules
                .resources
                .get(key)
                .is_some_and(|r| r.class == crate::rules::ResourceClass::Bonus)
        }) {
            tile.resource = None;
        }
    }
    crate::environment::refresh_city_free_power(rules, game, city);
    crate::city_economy::assign_citizens(rules, game, city);
}

pub(crate) fn complete_sides(rules: &Ruleset, game: &mut Game, city: CityId, plan: &CanalPlan) {
    for side in &plan.districts {
        let id = game
            .board
            .get(side.plot)
            .and_then(|p| p.district)
            .expect("validated canal footprint");
        game.districts.get_mut(id).unwrap().construction =
            crate::production::ConstructionStatus::Complete;
        crate::religion::district_completed(rules, game, city, id);
        let item = Production::District {
            kind: side.kind.clone(),
            plot: side.plot,
            layout: DistrictLayout::NavalPassage { ports: side.ports },
        };
        crate::production::acquisition_completed(game, city, &item);
        let actor = game.cities.get(city).unwrap().owner;
        crate::engine::emit_game_event(
            game,
            crate::engine::GameEvent::ProductionCompleted {
                actor,
                city,
                item,
                source: crate::engine::ProductionSource::Grant,
            },
        );
    }
}

pub(crate) fn release_plan(game: &mut Game, city: CityId, plan: &CanalPlan) {
    for side in &plan.districts {
        if let Some(id) = game.board.get(side.plot).and_then(|p| p.district)
            && game.districts.get(id).is_some_and(|d| {
                d.city == city
                    && d.plot == side.plot
                    && d.kind == side.kind
                    && d.construction == crate::production::ConstructionStatus::Placed
                    && d.layout == DistrictLayout::NavalPassage { ports: side.ports }
            })
        {
            game.board.get_mut(side.plot).unwrap().district = None;
            game.districts.remove(id);
            game.cities
                .get_mut(city)
                .unwrap()
                .districts
                .retain(|i| *i != id);
        }
    }
}

fn ports(game: &Game, plot: PlotId) -> Option<&[PlotId; 2]> {
    let p = game.board.get(plot)?;
    if let Some(DistrictLayout::NavalPassage { ports }) = p
        .district
        .and_then(|id| game.districts.get(id))
        .map(|d| &d.layout)
    {
        return Some(ports);
    }
    if let Some(WonderLayout::Canal(plan)) = crate::production::wonder_layout(game, plot) {
        return Some(&plan.sides);
    }
    None
}
pub fn naval_edge(_rules: &Ruleset, game: &Game, from: PlotId, to: PlotId) -> bool {
    use crate::traversal::Ports;
    ports(game, from)
        .map_or(Ports::Unrestricted, Ports::Restricted)
        .admits(to)
        && ports(game, to)
            .map_or(Ports::Unrestricted, Ports::Restricted)
            .admits(from)
}

fn observed_ports(o: &Observation, plot: PlotId) -> crate::traversal::Ports<'_> {
    use crate::traversal::Ports;
    let Some(p) = o.known_tiles.get(&plot) else {
        return Ports::Unknown;
    };
    let layout = p.district.and_then(|id| {
        o.owned_districts
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, d)| &d.layout)
            .or_else(|| {
                o.domains
                    .tactics
                    .as_ref()
                    .and_then(|t| t.visible_districts.get(&id))
                    .map(|d| &d.layout)
            })
    });
    disclosed_ports(
        layout,
        o.construction
            .as_ref()
            .and_then(|facts| facts.wonder_sites.get(&plot))
            .map(|site| &site.layout),
    )
}

pub(crate) fn disclosed_ports<'a>(
    district: Option<&'a DistrictLayout>,
    wonder: Option<&'a WonderLayout>,
) -> crate::traversal::Ports<'a> {
    use crate::traversal::Ports;
    if let Some(DistrictLayout::NavalPassage { ports }) = district {
        return Ports::Restricted(ports);
    }
    match wonder {
        Some(WonderLayout::Canal(plan)) => Ports::Restricted(&plan.sides),
        Some(_) => Ports::Unrestricted,
        None => Ports::Unknown,
    }
}

/// Restrict known connections; missing/stale foreign facts remain conditional.
pub fn observed_naval_edge(o: &Observation, from: PlotId, to: PlotId) -> bool {
    observed_ports(o, from).admits(to) && observed_ports(o, to).admits(from)
}

pub(crate) fn validate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    let geometry = game.board.geometry();
    for (_, d) in game.districts.iter() {
        match &d.layout {
            DistrictLayout::SinglePlot if is_canal(rules, &d.kind) => {
                return Err("Canal district lacks its physical connection".into());
            }
            DistrictLayout::NavalPassage { ports }
                if !is_canal(rules, &d.kind) || !ports_valid(geometry, d.plot, *ports) =>
            {
                return Err("invalid Canal district connection".into());
            }
            _ => {}
        }
    }
    for (&plot, site) in &game.world.wonder_sites {
        match &site.layout {
            WonderLayout::Canal(plan)
                if !is_panama(rules, &site.kind)
                    || !plan.valid_shape(geometry, plot)
                    || plan.districts.iter().any(|d| !is_canal(rules, &d.kind)) =>
            {
                return Err("invalid retained Canal wonder layout".into());
            }
            WonderLayout::SinglePlot if is_panama(rules, &site.kind) => {
                return Err("Canal wonder site lacks layout".into());
            }
            _ => {}
        }
    }
    for (city, c) in game.cities.iter() {
        for entry in &c.production_bank.investments {
            match &entry.item {
                Production::District { kind, plot, layout } => {
                    if game
                        .board
                        .get(*plot)
                        .and_then(|p| p.district)
                        .and_then(|id| game.districts.get(id))
                        .is_none_or(|d| d.kind != *kind || d.layout != *layout)
                    {
                        return Err("district commitment layout mismatch".into());
                    }
                }
                Production::Wonder {
                    kind,
                    plot,
                    layout: WonderLayout::Canal(plan),
                } => {
                    if !is_panama(rules, kind) || !plan.valid_shape(geometry, *plot) {
                        return Err("invalid Canal wonder commitment".into());
                    }
                    for side in &plan.districts {
                        if game
                            .board
                            .get(side.plot)
                            .and_then(|p| p.district)
                            .and_then(|id| game.districts.get(id))
                            .is_none_or(|d| {
                                d.city != city
                                    || d.kind != side.kind
                                    || d.layout
                                        != DistrictLayout::NavalPassage { ports: side.ports }
                                    || d.construction
                                        != crate::production::ConstructionStatus::Placed
                            })
                        {
                            return Err("Canal wonder footprint mismatch".into());
                        }
                    }
                }
                Production::Wonder { kind, .. } if is_panama(rules, kind) => {
                    return Err("Canal wonder lacks layout".into());
                }
                _ => {}
            }
        }
    }
    Ok(())
}

impl CanalPlan {
    pub fn valid_shape(&self, geometry: HexGeometry, plot: PlotId) -> bool {
        let Some(h) = geometry.hex(plot) else {
            return false;
        };
        self.axis < 3
            && self.sides[0] != self.sides[1]
            && geometry.id_at(h.neighbor(self.axis as usize)) == Some(self.sides[0])
            && geometry.id_at(h.neighbor(self.axis as usize + 3)) == Some(self.sides[1])
            && (1..=2).contains(&self.districts.len())
            && self.districts.windows(2).all(|w| w[0].plot < w[1].plot)
            && self.districts.iter().all(|d| {
                self.sides.contains(&d.plot)
                    && ports_valid(geometry, d.plot, d.ports)
                    && d.ports.contains(&plot)
            })
    }
}
