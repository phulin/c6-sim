use super::{HexGeometry, MovementEdges, RiverEdge, RiverEdges};
use crate::model::Shared;
use crate::{
    ids::{PlayerId, PlotId},
    model::Plot,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::{Deref, DerefMut},
    slice,
    sync::{Arc, Mutex},
};

/// Board plots in stable PlotId order, serialized as a plain array.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlotStorage {
    plots: Vec<Plot>,
    #[serde(skip)]
    resources: Mutex<Option<OwnedResourcePlots>>,
    #[serde(skip)]
    city_sites: Mutex<Option<CitySitePlots>>,
    #[serde(skip)]
    movement_edges: Option<MovementEdges>,
}

impl Clone for PlotStorage {
    fn clone(&self) -> Self {
        self.plots.clone().into()
    }
}

impl PartialEq for PlotStorage {
    fn eq(&self, other: &Self) -> bool {
        self.plots == other.plots
    }
}

impl From<Vec<Plot>> for PlotStorage {
    fn from(plots: Vec<Plot>) -> Self {
        Self {
            plots,
            resources: Mutex::default(),
            city_sites: Mutex::default(),
            movement_edges: None,
        }
    }
}

impl From<PlotStorage> for Vec<Plot> {
    fn from(storage: PlotStorage) -> Self {
        storage.plots
    }
}

impl Deref for PlotStorage {
    type Target = Vec<Plot>;

    fn deref(&self) -> &Self::Target {
        &self.plots
    }
}

impl DerefMut for PlotStorage {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // An arbitrary mutable slice or Vec edit may rewrite or reorder every plot.
        *self.resources.get_mut().unwrap() = None;
        *self.city_sites.get_mut().unwrap() = None;
        self.movement_edges = None;
        &mut self.plots
    }
}

impl<'a> IntoIterator for &'a PlotStorage {
    type Item = &'a Plot;
    type IntoIter = slice::Iter<'a, Plot>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a mut PlotStorage {
    type Item = &'a mut Plot;
    type IntoIter = slice::IterMut<'a, Plot>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl IntoIterator for PlotStorage {
    type Item = Plot;
    type IntoIter = std::vec::IntoIter<Plot>;

    fn into_iter(self) -> Self::IntoIter {
        self.plots.into_iter()
    }
}

impl PlotStorage {
    pub(crate) fn get_plot_mut(&mut self, id: PlotId) -> Option<&mut Plot> {
        let plot = self.plots.get_mut(id.0 as usize)?;
        if let Some(resources) = self.resources.get_mut().unwrap() {
            resources.previous_owners.push((id, resource_owner(plot)));
        }
        if let Some(sites) = self.city_sites.get_mut().unwrap() {
            sites.edited.push((id, has_city_site(plot)));
        }
        if let Some(edges) = &mut self.movement_edges {
            edges.mark_edited(id);
        }
        Some(plot)
    }

    pub(super) fn movement_edges(&self) -> Option<&MovementEdges> {
        self.movement_edges.as_ref()
    }

    pub(super) fn refresh_movement_edges(
        &mut self,
        geometry: HexGeometry,
        rivers: &RiverEdges,
        cliffs: &Shared<BTreeSet<RiverEdge>>,
    ) {
        if let Some(edges) = &mut self.movement_edges {
            edges.refresh(geometry, &self.plots, rivers, cliffs);
        } else {
            self.movement_edges = Some(MovementEdges::new(geometry, self, rivers, cliffs));
        }
    }

    /// Candidates depend only on raw plot ownership and resource presence.
    /// Class, connection, accessibility and revelation are evaluated by the caller.
    pub(crate) fn owned_resource_plots(&self, owner: PlayerId) -> Option<Arc<Vec<PlotId>>> {
        let mut resources = self.resources.lock().unwrap();
        let resources = resources.get_or_insert_with(|| OwnedResourcePlots::new(&self.plots));
        resources.refresh(&self.plots);
        resources.by_owner.get(&owner).cloned()
    }

    /// Plots with a district or a completed wonder recorded on the tile.
    pub(crate) fn city_site_plots(&self) -> Arc<Vec<PlotId>> {
        let mut sites = self.city_sites.lock().unwrap();
        let sites = sites.get_or_insert_with(|| CitySitePlots::new(&self.plots));
        sites.refresh(&self.plots);
        Arc::clone(&sites.plots)
    }
}

#[derive(Debug)]
struct CitySitePlots {
    plots: Arc<Vec<PlotId>>,
    edited: Vec<(PlotId, bool)>,
}

impl CitySitePlots {
    fn new(plots: &[Plot]) -> Self {
        let plots = plots
            .iter()
            .enumerate()
            .filter(|(_, plot)| has_city_site(plot))
            .map(|(index, _)| PlotId(index as u32))
            .collect();
        Self {
            plots: Arc::new(plots),
            edited: Vec::new(),
        }
    }

    fn refresh(&mut self, plots: &[Plot]) {
        for (id, previous) in self.edited.drain(..) {
            let current = has_city_site(&plots[id.0 as usize]);
            if previous == current {
                continue;
            }
            match (self.plots.binary_search(&id), current) {
                (Ok(index), false) => {
                    Arc::make_mut(&mut self.plots).remove(index);
                }
                (Err(index), true) => Arc::make_mut(&mut self.plots).insert(index, id),
                // A plot can be edited several times before the index is read.
                _ => {}
            }
        }
    }
}

fn has_city_site(plot: &Plot) -> bool {
    plot.district.is_some() || plot.wonder.is_some()
}

#[derive(Debug, Default)]
struct OwnedResourcePlots {
    by_owner: BTreeMap<PlayerId, Arc<Vec<PlotId>>>,
    previous_owners: Vec<(PlotId, Option<PlayerId>)>,
}

impl OwnedResourcePlots {
    fn new(plots: &[Plot]) -> Self {
        let mut resources = Self::default();
        for (index, plot) in plots.iter().enumerate() {
            if let Some(owner) = resource_owner(plot) {
                Arc::make_mut(resources.by_owner.entry(owner).or_default())
                    .push(PlotId(index as u32));
            }
        }
        resources
    }

    fn refresh(&mut self, plots: &[Plot]) {
        // Only the first edit records the owner present in the existing index.
        self.previous_owners.sort_by_key(|&(id, _)| id);
        self.previous_owners.dedup_by_key(|change| change.0);
        for (id, previous) in self.previous_owners.drain(..) {
            let current = resource_owner(&plots[id.0 as usize]);
            if previous == current {
                continue;
            }
            if let Some(owner) = previous {
                let owned = Arc::make_mut(self.by_owner.get_mut(&owner).unwrap());
                owned.remove(owned.binary_search(&id).unwrap());
                if owned.is_empty() {
                    self.by_owner.remove(&owner);
                }
            }
            if let Some(owner) = current {
                let owned = Arc::make_mut(self.by_owner.entry(owner).or_default());
                let index = owned.partition_point(|&plot| plot < id);
                owned.insert(index, id);
            }
        }
    }
}

fn resource_owner(plot: &Plot) -> Option<PlayerId> {
    plot.resource.and(plot.owner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ids::DistrictId,
        model::{ResourceKind, WonderKind},
    };

    #[test]
    fn city_sites_follow_scoped_bulk_and_loaded_plot_edits() {
        let mut plots: PlotStorage = vec![Plot::default(); 32].into();
        let empty = plots.city_site_plots();
        let district = PlotId(5);
        let wonder = PlotId(2);
        plots.get_plot_mut(district).unwrap().district = Some(DistrictId(0));
        plots.get_plot_mut(wonder).unwrap().wonder = Some(WonderKind::Oracle);
        plots.get_plot_mut(district).unwrap().district = None;
        plots.get_plot_mut(district).unwrap().district = Some(DistrictId(1));
        let sites = plots.city_site_plots();
        assert_eq!(*sites, [wonder, district]);
        assert!(empty.is_empty());

        plots.get_plot_mut(district).unwrap().owner = Some(PlayerId(0));
        assert!(Arc::ptr_eq(&sites, &plots.city_site_plots()));
        plots.get_plot_mut(wonder).unwrap().wonder = None;
        assert_eq!(*plots.city_site_plots(), [district]);

        plots.swap(district.0 as usize, 0);
        let wire = serde_json::to_string(&plots).unwrap();
        let loaded: PlotStorage = serde_json::from_str(&wire).unwrap();
        for current in [&plots, &loaded] {
            assert_eq!(*current.city_site_plots(), [PlotId(0)]);
            assert_eq!(serde_json::to_string(current).unwrap(), wire);
        }
    }

    #[test]
    fn owned_resource_plots_reuses_candidates_and_applies_each_edited_plot() {
        let owner = PlayerId(2);
        let previous = PlayerId(0);
        let intermediate = PlayerId(1);
        let lower = PlotId(8);
        let higher = PlotId(24);
        let mut plots: PlotStorage = vec![Plot::default(); 1_024].into();
        plots[lower.0 as usize].owner = Some(previous);
        plots[lower.0 as usize].resource = Some(ResourceKind::Silk);
        plots[higher.0 as usize].owner = Some(owner);
        plots[higher.0 as usize].resource = Some(ResourceKind::Silk);
        assert_eq!(*plots.owned_resource_plots(previous).unwrap(), [lower]);
        let original = plots.owned_resource_plots(owner).unwrap();
        assert_eq!(*original, [higher]);
        for current in [intermediate, owner] {
            plots.get_plot_mut(lower).unwrap().owner = Some(current);
        }
        assert!(plots.owned_resource_plots(previous).is_none());
        assert!(plots.owned_resource_plots(intermediate).is_none());
        let updated = plots.owned_resource_plots(owner).unwrap();
        assert_eq!(*updated, [lower, higher]);
        assert_eq!(*original, [higher]);
        plots.get_plot_mut(higher).unwrap().resource = Some(ResourceKind::Tea);
        assert!(Arc::ptr_eq(
            &updated,
            &plots.owned_resource_plots(owner).unwrap()
        ));

        // Slice edits and loads rebuild from the current authoritative array.
        plots.swap(lower.0 as usize, 0);
        let wire = serde_json::to_string(&plots).unwrap();
        let loaded: PlotStorage = serde_json::from_str(&wire).unwrap();
        assert!(wire.starts_with('['));
        for current in [&plots, &loaded] {
            assert_eq!(
                *current.owned_resource_plots(owner).unwrap(),
                [PlotId(0), higher]
            );
            assert_eq!(serde_json::to_string(current).unwrap(), wire);
        }
    }
}
