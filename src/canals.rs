//! Bounded public-reference canal geometry and derived naval access.
//! This simulator profile accepts two openings, straight or a 60-degree bend,
//! with land on the remaining sides. Ordinary canals never join other canals.
use crate::model::DistrictKind;
use crate::{content::STOCK_RULESET_ID, hex::HexGeometry, ids::*, model::*, rules::Ruleset};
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
    pub kind: DistrictKind,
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

pub fn is_canal(rules: &Ruleset, kind: DistrictKind) -> bool {
    rules.districts.get(kind).is_some_and(|d| d.naval_passage)
}
pub fn is_panama(rules: &Ruleset, kind: &str) -> bool {
    rules
        .wonders
        .get(kind)
        .is_some_and(crate::rules::WonderDef::has_canal_layout)
}

pub fn naval_passage(rules: &Ruleset, game: &Game, plot: PlotId) -> bool {
    let Some(p) = game.board.get(plot) else {
        return false;
    };
    p.district
        .and_then(|id| game.districts.get(id))
        .is_some_and(|d| {
            d.plot == plot
                && is_canal(rules, d.kind)
                && crate::production::district_completed(d)
                && (!d.pillaged || rules.id == STOCK_RULESET_ID && d.naval_access_while_pillaged)
        })
        || p.wonder
            .as_ref()
            .is_some_and(|kind| is_panama(rules, kind) && game.world.wonders.contains_key(kind))
}

/// Access to a City Center, Canal or Panama Canal for a ship landing on land.
pub fn naval_access(rules: &Ruleset, game: &Game, plot: PlotId) -> bool {
    let Some(tile) = game.board.get(plot) else {
        return false;
    };
    if let Some(city) = tile.city {
        if rules.id != STOCK_RULESET_ID {
            return true;
        }
        return game.cities.get(city).is_some_and(|city| {
            city.plot == plot
                && city
                    .naval_access
                    .unwrap_or_else(|| base_city_access(game, plot))
        });
    }
    naval_passage(rules, game, plot)
}

fn base_city_access(game: &Game, plot: PlotId) -> bool {
    game.board.neighbors(plot).into_iter().any(|neighbor| {
        game.board
            .get(neighbor)
            .is_some_and(crate::query::is_navigable_water)
            && crate::geography::passable(game, neighbor)
    })
}

pub(crate) fn rebuild_city_access(game: &mut Game, city: CityId) {
    let plot = game.cities.get(city).unwrap().plot;
    let access = base_city_access(game, plot);
    game.cities.get_mut(city).unwrap().naval_access = Some(access);
}

pub(crate) fn initialize_missing_city_access(game: &mut Game) {
    let cities: Vec<_> = game
        .cities
        .iter()
        .filter_map(|(id, city)| city.naval_access.is_none().then_some(id))
        .collect();
    for city in cities {
        rebuild_city_access(game, city);
    }
}

fn mark_neighbor_city_access(game: &mut Game, plot: PlotId) {
    for neighbor in game.board.neighbors(plot) {
        if let Some(city) = game.board.get(neighbor).and_then(|tile| tile.city)
            && let Some(city) = game.cities.get_mut(city)
            && city.plot == neighbor
        {
            city.naval_access = Some(true);
        }
    }
}

pub(crate) fn district_completed(rules: &Ruleset, game: &mut Game, district: DistrictId) {
    if rules.id == STOCK_RULESET_ID
        && let Some(district) = game.districts.get(district)
        && is_canal(rules, district.kind)
    {
        mark_neighbor_city_access(game, district.plot);
    }
}

pub(crate) fn restore_transferred_city_canals(rules: &Ruleset, game: &mut Game, city: CityId) {
    let canals: Vec<_> = game
        .cities
        .get(city)
        .unwrap()
        .districts
        .iter()
        .copied()
        .filter(|&id| {
            game.districts.get(id).is_some_and(|district| {
                is_canal(rules, district.kind) && crate::production::district_completed(district)
            })
        })
        .collect();
    for id in canals {
        let district = game.districts.get_mut(id).unwrap();
        district.naval_access_while_pillaged = false;
        let plot = district.plot;
        if !district.pillaged {
            mark_neighbor_city_access(game, plot);
        }
    }
}

pub(crate) fn restore_stock_naval_access(rules: &Ruleset, game: &mut Game) {
    let cities: Vec<_> = game.cities.iter().map(|(id, _)| id).collect();
    for city in cities {
        rebuild_city_access(game, city);
    }
    let mut canals = Vec::new();
    for (_, district) in game.districts.iter_mut() {
        let complete_canal =
            is_canal(rules, district.kind) && crate::production::district_completed(district);
        district.naval_access_while_pillaged = complete_canal && district.pillaged;
        if complete_canal {
            canals.push(district.plot);
        }
    }
    for plot in canals {
        mark_neighbor_city_access(game, plot);
    }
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
            kind: side.kind,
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
        game.remove_improvement(side.plot);
        let tile = game.board.get_mut(side.plot).unwrap();
        tile.district = Some(id);
        if tile.resource.as_deref().is_some_and(|key| {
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
        district_completed(rules, game, id);
        crate::religion::district_completed(rules, game, city, id);
        let item = Production::District {
            kind: side.kind,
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
                plaza_legacy_resolved: false,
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
            game.remove_district(id);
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
/// Check the recorded Canal layout's ports for systems with directional connections.
pub fn naval_edge(_rules: &Ruleset, game: &Game, from: PlotId, to: PlotId) -> bool {
    use crate::traversal::Ports;
    ports(game, from)
        .map_or(Ports::Unrestricted, Ports::Restricted)
        .admits(to)
        && ports(game, to)
            .map_or(Ports::Unrestricted, Ports::Restricted)
            .admits(from)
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

pub(crate) fn validate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    let geometry = game.board.geometry();
    for (_, d) in game.districts.iter() {
        if d.naval_access_while_pillaged
            && (rules.id != STOCK_RULESET_ID
                || !d.pillaged
                || !is_canal(rules, d.kind)
                || !crate::production::district_completed(d))
        {
            return Err("unexpected naval access through a pillaged district".into());
        }
        match &d.layout {
            DistrictLayout::SinglePlot if is_canal(rules, d.kind) => {
                return Err("Canal district lacks its physical connection".into());
            }
            DistrictLayout::NavalPassage { ports }
                if !is_canal(rules, d.kind) || !ports_valid(geometry, d.plot, *ports) =>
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
                    || plan.districts.iter().any(|d| !is_canal(rules, d.kind)) =>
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hex::Board, setup};

    #[test]
    fn removing_a_canal_leaves_city_access_until_stock_reload() {
        let rules = Ruleset::stock();
        let mut game = setup::new_game(
            &rules,
            setup::GameConfig {
                city_states: 0,
                ..Default::default()
            },
        )
        .unwrap();
        game.board = Board::new(5, 5, false, Plot::default());
        let owner = game.active_player;
        let center = PlotId(11);
        let canal = PlotId(12);
        let water = PlotId(13);
        game.board.get_mut(water).unwrap().terrain = Terrain::Coast;
        let city = crate::lifecycle::insert_city(
            &mut game,
            City {
                owner,
                plot: center,
                territory: [center, canal].into(),
                ..Default::default()
            },
        );
        game.board.get_mut(center).unwrap().city = Some(city);
        let district = game.insert_district(District {
            city,
            kind: DistrictKind::Canal,
            plot: canal,
            layout: DistrictLayout::NavalPassage {
                ports: [center, water],
            },
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        game.board.get_mut(canal).unwrap().district = Some(district);
        assert!(!naval_access(&rules, &game, center));

        district_completed(&rules, &mut game, district);
        assert!(naval_access(&rules, &game, center));
        crate::lifecycle::remove_district(&rules, &mut game, district);
        assert!(!naval_access(&rules, &game, canal));
        assert!(naval_access(&rules, &game, center));

        restore_stock_naval_access(&rules, &mut game);
        assert!(!naval_access(&rules, &game, center));
    }
}
