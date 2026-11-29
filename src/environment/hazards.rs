use super::HazardMetadata;
use crate::ids::PlotId;
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, btree_map},
    ops::{Deref, DerefMut},
};

/// Plot hazard metadata with an index of land a Flood Barrier can reclaim.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(transparent)]
pub struct HazardStore {
    entries: BTreeMap<PlotId, HazardMetadata>,
    #[serde(skip)]
    coastal_floods: BTreeSet<PlotId>,
    #[serde(skip)]
    touched: Vec<PlotId>,
    #[serde(skip)]
    rebuild: bool,
}

impl HazardStore {
    pub fn get_mut(&mut self, plot: &PlotId) -> Option<&mut HazardMetadata> {
        let hazard = self.entries.get_mut(plot)?;
        self.touched.push(*plot);
        Some(hazard)
    }

    pub fn entry(&mut self, plot: PlotId) -> btree_map::Entry<'_, PlotId, HazardMetadata> {
        self.touched.push(plot);
        self.entries.entry(plot)
    }

    pub fn insert(&mut self, plot: PlotId, hazard: HazardMetadata) -> Option<HazardMetadata> {
        if hazard.coastal_flooded() {
            self.coastal_floods.insert(plot);
        } else {
            self.coastal_floods.remove(&plot);
        }
        self.entries.insert(plot, hazard)
    }

    pub fn remove(&mut self, plot: &PlotId) -> Option<HazardMetadata> {
        self.coastal_floods.remove(plot);
        self.entries.remove(plot)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.coastal_floods.clear();
        self.touched.clear();
        self.rebuild = false;
    }

    pub(super) fn coastal_floods(&mut self) -> &BTreeSet<PlotId> {
        if self.rebuild {
            self.coastal_floods = index_coastal_floods(&self.entries);
            self.touched.clear();
            self.rebuild = false;
        }
        for plot in self.touched.drain(..) {
            if self
                .entries
                .get(&plot)
                .is_some_and(HazardMetadata::coastal_flooded)
            {
                self.coastal_floods.insert(plot);
            } else {
                self.coastal_floods.remove(&plot);
            }
        }
        &self.coastal_floods
    }

    pub(super) fn reclaim_coastal_flood(&mut self, plot: PlotId) {
        self.entries.get_mut(&plot).unwrap().flooded = false;
        self.coastal_floods.remove(&plot);
    }
}

fn index_coastal_floods(entries: &BTreeMap<PlotId, HazardMetadata>) -> BTreeSet<PlotId> {
    entries
        .iter()
        .filter_map(|(&plot, hazard)| hazard.coastal_flooded().then_some(plot))
        .collect()
}

impl From<BTreeMap<PlotId, HazardMetadata>> for HazardStore {
    fn from(entries: BTreeMap<PlotId, HazardMetadata>) -> Self {
        let coastal_floods = index_coastal_floods(&entries);
        Self {
            entries,
            coastal_floods,
            ..Self::default()
        }
    }
}

impl<'de> Deserialize<'de> for HazardStore {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        BTreeMap::deserialize(deserializer).map(Self::from)
    }
}

impl Deref for HazardStore {
    type Target = BTreeMap<PlotId, HazardMetadata>;

    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}

impl DerefMut for HazardStore {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // Bulk edits can touch any key. Rebuild once before the next reconciliation.
        self.rebuild = true;
        &mut self.entries
    }
}

impl<'a> IntoIterator for &'a HazardStore {
    type Item = (&'a PlotId, &'a HazardMetadata);
    type IntoIter = btree_map::Iter<'a, PlotId, HazardMetadata>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.iter()
    }
}

impl<'a> IntoIterator for &'a mut HazardStore {
    type Item = (&'a PlotId, &'a mut HazardMetadata);
    type IntoIter = btree_map::IterMut<'a, PlotId, HazardMetadata>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}
