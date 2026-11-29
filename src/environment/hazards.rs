use super::HazardMetadata;
use crate::ids::PlotId;
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, btree_map},
    ops::{Deref, DerefMut},
};

/// Plot hazard metadata with sparse indexes for coastal floods, volcanoes and fires.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(transparent)]
pub struct HazardStore {
    entries: BTreeMap<PlotId, HazardMetadata>,
    #[serde(skip)]
    indexes: HazardIndexes,
    #[serde(skip)]
    touched: Vec<PlotId>,
    #[serde(skip)]
    rebuild: bool,
}

#[derive(Clone, Debug, Default)]
struct HazardIndexes {
    coastal_floods: BTreeSet<PlotId>,
    volcanoes: BTreeSet<PlotId>,
    fires: BTreeSet<PlotId>,
}

impl HazardIndexes {
    fn new(entries: &BTreeMap<PlotId, HazardMetadata>) -> Self {
        let mut indexes = Self::default();
        for (&plot, hazard) in entries {
            if hazard.coastal_flooded() {
                indexes.coastal_floods.insert(plot);
            }
            if is_volcano(hazard) {
                indexes.volcanoes.insert(plot);
            }
            if has_fire_deadline(hazard) {
                indexes.fires.insert(plot);
            }
        }
        indexes
    }

    fn refresh(&mut self, plot: PlotId, hazard: Option<&HazardMetadata>) {
        set_membership(
            &mut self.coastal_floods,
            plot,
            hazard.is_some_and(HazardMetadata::coastal_flooded),
        );
        set_membership(&mut self.volcanoes, plot, hazard.is_some_and(is_volcano));
        set_membership(&mut self.fires, plot, hazard.is_some_and(has_fire_deadline));
    }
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
        self.indexes.refresh(plot, Some(&hazard));
        self.entries.insert(plot, hazard)
    }

    pub fn remove(&mut self, plot: &PlotId) -> Option<HazardMetadata> {
        self.indexes.refresh(*plot, None);
        self.entries.remove(plot)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.indexes = HazardIndexes::default();
        self.touched.clear();
        self.rebuild = false;
    }

    pub(super) fn coastal_floods(&mut self) -> &BTreeSet<PlotId> {
        self.refresh_indexes();
        &self.indexes.coastal_floods
    }

    pub(super) fn volcanoes(&mut self) -> &BTreeSet<PlotId> {
        self.refresh_indexes();
        &self.indexes.volcanoes
    }

    pub(super) fn fires(&mut self) -> &BTreeSet<PlotId> {
        self.refresh_indexes();
        &self.indexes.fires
    }

    fn refresh_indexes(&mut self) {
        if std::mem::take(&mut self.rebuild) {
            self.indexes = HazardIndexes::new(&self.entries);
            self.touched.clear();
            return;
        }
        for plot in self.touched.drain(..) {
            self.indexes.refresh(plot, self.entries.get(&plot));
        }
    }

    pub(super) fn reclaim_coastal_flood(&mut self, plot: PlotId) {
        self.entries.get_mut(&plot).unwrap().flooded = false;
        self.indexes.coastal_floods.remove(&plot);
    }
}

fn set_membership(index: &mut BTreeSet<PlotId>, plot: PlotId, present: bool) {
    if present {
        index.insert(plot);
    } else {
        index.remove(&plot);
    }
}

fn is_volcano(hazard: &HazardMetadata) -> bool {
    hazard.volcano && !hazard.submerged
}

fn has_fire_deadline(hazard: &HazardMetadata) -> bool {
    hazard.fire_until > 0 || hazard.fire_regrowth_until > 0
}

impl From<BTreeMap<PlotId, HazardMetadata>> for HazardStore {
    fn from(entries: BTreeMap<PlotId, HazardMetadata>) -> Self {
        let indexes = HazardIndexes::new(&entries);
        Self {
            entries,
            indexes,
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
