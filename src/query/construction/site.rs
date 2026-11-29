use super::{TileTerrain, WonderPlacement};
use crate::{
    hex::HexGeometry,
    ids::{PlayerId, PlotId},
    model::{City, Feature, Player, Plot, SightMembership, bookkeeping::PlotBitmap},
    query,
};
use std::collections::BTreeMap;

pub(super) fn observed_tile<'a>(
    plots: &'a BTreeMap<PlotId, Plot>,
    visible: &SightMembership,
    plot: PlotId,
) -> Option<&'a Plot> {
    visible.contains(&plot).then(|| plots.get(&plot)).flatten()
}

pub(super) fn vacant_owned_site(tile: &Plot, owner: PlayerId) -> bool {
    tile.owner == Some(owner)
        && tile.city.is_none()
        && tile.district.is_none()
        && tile.wonder.is_none()
}

pub(super) fn within_district_radius(distance: Option<u32>) -> bool {
    distance.is_some_and(|distance| distance <= 3)
}

pub(super) fn new_district_site(tile: &Plot, owner: PlayerId) -> bool {
    vacant_owned_site(tile, owner) && open_site_terrain(tile, false)
}

pub(super) fn open_site_terrain(tile: &Plot, allows_mountain: bool) -> bool {
    tile.feature != Some(Feature::Ice) && (tile.terrain != TileTerrain::Mountain || allows_mountain)
}

pub(super) fn district_coast_matches(tile: &Plot, coastal: bool) -> bool {
    coastal == query::is_water(tile)
}

/// Requirements that depend only on the wonder's own tile.
pub(super) fn wonder_tile_requirement(tile: &Plot, placement: &WonderPlacement) -> Option<bool> {
    use WonderPlacement::*;
    Some(match placement {
        Land => query::is_passable_land(tile),
        Flat => !tile.hills,
        Hills => tile.hills,
        Water => query::is_water(tile),
        Coast => tile.terrain == TileTerrain::Coast,
        Mountain => tile.terrain == TileTerrain::Mountain,
        River | AdjacentRiver => tile.river,
        Feature(feature) => tile.feature == Some(*feature),
        FeatureEither(a, b) => tile.feature == Some(*a) || tile.feature == Some(*b),
        Terrain(terrain) => tile.terrain == *terrain,
        GrasslandOrPlains => matches!(tile.terrain, TileTerrain::Grassland | TileTerrain::Plains),
        TundraOrSnow => matches!(tile.terrain, TileTerrain::Tundra | TileTerrain::Snow),
        NotTundraSnow => !matches!(tile.terrain, TileTerrain::Tundra | TileTerrain::Snow),
        _ => return None,
    })
}

/// City territory narrowed to anchors whose disclosed state could admit construction.
/// Placed districts are discovered separately from the city's district records.
#[derive(Debug)]
pub(crate) struct ObservedConstructionPlots {
    pub(super) district: ConstructionAnchors,
    pub(super) wonder: ConstructionAnchors,
}

impl ObservedConstructionPlots {
    pub(crate) fn new(len: usize, geometry: HexGeometry, city: &City, actor: &Player) -> Self {
        let mut plots = Self {
            district: ConstructionAnchors::new(len),
            wonder: ConstructionAnchors::new(len),
        };
        for &plot in &city.territory {
            let tile = observed_tile(&actor.known_plots, &actor.visible, plot);
            if within_district_radius(geometry.distance(city.plot, plot))
                && tile.is_none_or(|tile| new_district_site(tile, city.owner))
            {
                plots.district.insert(plot);
            }
            // Placed wonders still require vacancy and ownership. Their other
            // terrain requirements were already satisfied at initial placement.
            if tile.is_none_or(|tile| vacant_owned_site(tile, city.owner)) {
                plots.wonder.insert(plot);
            }
        }
        plots
    }
}

#[derive(Debug)]
pub(super) struct ConstructionAnchors {
    on_board: PlotBitmap,
    // Preserve authored territory beyond the stored board without sizing a
    // bitmap from a caller-supplied ID or unchecked snapshot dimensions.
    outside_board: Vec<PlotId>,
}

impl ConstructionAnchors {
    fn new(len: usize) -> Self {
        Self {
            on_board: PlotBitmap::new(len),
            outside_board: Vec::new(),
        }
    }

    fn insert(&mut self, plot: PlotId) {
        if self.on_board.insert(plot).is_none() {
            self.outside_board.push(plot);
        }
    }

    pub(super) fn ids(&self) -> impl Iterator<Item = PlotId> + '_ {
        self.on_board
            .ids()
            .chain(self.outside_board.iter().copied())
    }

    pub(super) fn contains(&self, plot: PlotId) -> bool {
        self.on_board
            .contains(plot)
            .unwrap_or_else(|| self.outside_board.binary_search(&plot).is_ok())
    }
}
