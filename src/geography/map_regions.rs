//! Map Regions and their associated passable Areas as recorded during map setup.
use crate::{hex::Board, ids::PlotId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Stable ID within a map's Region partition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MapRegionId(pub u32);

/// Stable ID within a map's passable Areas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AreaId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    /// Number of plots in the Area at map setup.
    pub size: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapRegion {
    pub id: MapRegionId,
    pub area: Option<AreaId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Partition {
    pub plot_regions: BTreeMap<PlotId, MapRegionId>,
    /// Map analysis iteration order, independent of ID and plot order.
    pub regions: Vec<MapRegion>,
    pub areas: BTreeMap<AreaId, Area>,
}

impl Partition {
    pub(crate) fn footprint_sizes(&self) -> BTreeMap<MapRegionId, usize> {
        let mut sizes = BTreeMap::new();
        for &id in self.plot_regions.values() {
            *sizes.entry(id).or_default() += 1;
        }
        sizes
    }

    pub(super) fn validate(&self, board: &Board) -> Result<(), String> {
        // The partition describes initial geography. Later flooding can change
        // a plot's passability and terrain while preserving its membership.
        if self
            .plot_regions
            .keys()
            .any(|&plot| board.get(plot).is_none())
        {
            return Err("Map Region plot outside board".into());
        }
        let mut sizes = self.footprint_sizes();
        for region in &self.regions {
            if sizes.remove(&region.id).is_none() {
                return Err("duplicate or empty Map Region".into());
            }
            if region
                .area
                .is_some_and(|area| !self.areas.contains_key(&area))
            {
                return Err("Map Region references unknown Area".into());
            }
        }
        if !sizes.is_empty() {
            return Err("plot references unknown Map Region".into());
        }
        let mut remaining = board.plots.len();
        for area in self.areas.values() {
            if area.size == 0 || area.size > remaining {
                return Err("invalid passable Area size".into());
            }
            remaining -= area.size;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geography::State,
        model::{Plot, Terrain},
    };

    const REGION: MapRegionId = MapRegionId(4);
    const AREA: AreaId = AreaId(7);

    fn fixture() -> (Board, Partition) {
        let board = Board::new(3, 1, false, Plot::default());
        let partition = Partition {
            plot_regions: [(PlotId(0), REGION), (PlotId(1), REGION)].into(),
            regions: vec![MapRegion {
                id: REGION,
                area: Some(AREA),
            }],
            areas: [(AREA, Area { size: 3 })].into(),
        };
        (board, partition)
    }

    #[test]
    fn geography_snapshots_preserve_the_partition_and_default_to_absent() {
        let (mut board, partition) = fixture();
        board.get_mut(PlotId(1)).unwrap().terrain = Terrain::Mountain;
        let state = State {
            map_regions: Some(partition.clone()),
            ..Default::default()
        };
        let mut snapshot = serde_json::to_value(state).unwrap();
        let restored: State = serde_json::from_value(snapshot.clone()).unwrap();
        assert_eq!(restored.map_regions, Some(partition));
        assert!(restored.map_regions.unwrap().validate(&board).is_ok());

        snapshot.as_object_mut().unwrap().remove("map_regions");
        let legacy: State = serde_json::from_value(snapshot).unwrap();
        assert!(legacy.map_regions.is_none());
        assert!(
            serde_json::to_value(legacy)
                .unwrap()
                .get("map_regions")
                .is_none()
        );
    }

    #[test]
    fn validates_plot_and_area_references_and_sizes() {
        let (board, valid) = fixture();
        assert_eq!(valid.footprint_sizes(), [(REGION, 2)].into());

        let mut bad = valid.clone();
        bad.plot_regions.insert(PlotId(3), REGION);
        assert!(bad.validate(&board).is_err());

        let mut bad = valid.clone();
        bad.plot_regions.insert(PlotId(2), MapRegionId(8));
        assert!(bad.validate(&board).is_err());

        let mut bad = valid.clone();
        bad.regions.push(bad.regions[0]);
        assert!(bad.validate(&board).is_err());

        let mut bad = valid.clone();
        bad.areas.clear();
        assert!(bad.validate(&board).is_err());

        let mut bad = valid.clone();
        bad.areas.get_mut(&AREA).unwrap().size = 0;
        assert!(bad.validate(&board).is_err());

        let mut bad = valid;
        bad.areas.insert(AreaId(8), Area { size: 1 });
        assert!(bad.validate(&board).is_err());
    }
}
