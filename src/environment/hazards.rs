use super::HazardMetadata;
use crate::{
    ids::{Id, PlotId},
    yields::Yields,
};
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
    effects: Vec<PlotEffects>,
}

/// Conservative membership for live effects. A set bit still requires reading metadata.
#[derive(Clone, Copy, Debug)]
pub(super) struct PlotEffects(u8);

impl PlotEffects {
    const NONE: Self = Self(0);
    const UNKNOWN: Self = Self(u8::MAX);
    pub(super) const FALLOUT: Self = Self(1);
    pub(super) const COASTAL_FLOOD: Self = Self(2);
    const FERTILITY_OR_WEATHER: Self = Self(4);
    pub(super) const YIELD: Self =
        Self(Self::FALLOUT.0 | Self::COASTAL_FLOOD.0 | Self::FERTILITY_OR_WEATHER.0);

    fn from_hazard(hazard: &HazardMetadata) -> Self {
        let mut mask = Self::NONE;
        if hazard.fallout_until != 0 {
            mask.0 |= Self::FALLOUT.0;
        }
        if hazard.coastal_flooded() {
            mask.0 |= Self::COASTAL_FLOOD.0;
        }
        if hazard.drought_until != 0 || hazard.fire_until != 0 || hazard.fertility != Yields::ZERO {
            mask.0 |= Self::FERTILITY_OR_WEATHER.0;
        }
        mask
    }
}

impl HazardIndexes {
    fn new(entries: &BTreeMap<PlotId, HazardMetadata>) -> Self {
        let mut indexes = Self {
            // Cover the dense stock board without sizing the allocation from unchecked plot IDs.
            effects: vec![PlotEffects::NONE; entries.len()],
            ..Self::default()
        };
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
            indexes.set_effects(plot, PlotEffects::from_hazard(hazard));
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
        self.set_effects(
            plot,
            hazard.map_or(PlotEffects::NONE, PlotEffects::from_hazard),
        );
    }

    fn set_effects(&mut self, plot: PlotId, effects: PlotEffects) {
        if let Some(slot) = self.effects.get_mut(plot.index()) {
            *slot = effects;
        }
    }
}

impl HazardStore {
    /// Read metadata unless the index rules out every requested effect on this plot.
    /// The caller still checks live deadlines and protection.
    pub(super) fn get_with_effect(
        &self,
        plot: PlotId,
        effects: PlotEffects,
    ) -> Option<&HazardMetadata> {
        if !self.rebuild
            && self
                .indexes
                .effects
                .get(plot.index())
                .is_some_and(|indexed| indexed.0 & effects.0 == 0)
        {
            return None;
        }
        self.entries.get(&plot)
    }

    pub fn get_mut(&mut self, plot: &PlotId) -> Option<&mut HazardMetadata> {
        let hazard = self.entries.get_mut(plot)?;
        self.touched.push(*plot);
        self.indexes.set_effects(*plot, PlotEffects::UNKNOWN);
        Some(hazard)
    }

    pub fn entry(&mut self, plot: PlotId) -> btree_map::Entry<'_, PlotId, HazardMetadata> {
        self.touched.push(plot);
        self.indexes.set_effects(plot, PlotEffects::UNKNOWN);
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
        let hazard = self.entries.get_mut(&plot).unwrap();
        hazard.flooded = false;
        self.indexes
            .set_effects(plot, PlotEffects::from_hazard(hazard));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_effect_reads_see_entry_edits_and_bulk_rebuilds() {
        let plot = PlotId(0);
        let mut hazards = HazardStore::from(BTreeMap::from([(plot, HazardMetadata::default())]));
        assert!(hazards.get(&plot).is_some());
        assert!(hazards.get_with_effect(plot, PlotEffects::YIELD).is_none());

        hazards.get_mut(&plot).unwrap().fallout_until = 8;
        assert_eq!(
            hazards
                .get_with_effect(plot, PlotEffects::FALLOUT)
                .unwrap()
                .fallout_until,
            8
        );
        assert!(hazards.fires().is_empty());
        assert!(
            hazards
                .get_with_effect(plot, PlotEffects::FALLOUT)
                .is_some()
        );
        assert!(
            hazards
                .get_with_effect(plot, PlotEffects::COASTAL_FLOOD)
                .is_none()
        );

        hazards.entry(plot).or_default().flooded = true;
        assert!(
            hazards
                .get_with_effect(plot, PlotEffects::COASTAL_FLOOD)
                .is_some()
        );
        assert!(hazards.coastal_floods().contains(&plot));
        hazards.reclaim_coastal_flood(plot);
        assert!(
            hazards
                .get_with_effect(plot, PlotEffects::COASTAL_FLOOD)
                .is_none()
        );
        assert!(
            hazards
                .get_with_effect(plot, PlotEffects::FALLOUT)
                .is_some()
        );

        for (_, hazard) in &mut hazards {
            hazard.fallout_until = 0;
            hazard.flooded = true;
        }
        assert!(
            hazards
                .get_with_effect(plot, PlotEffects::COASTAL_FLOOD)
                .is_some()
        );
        assert!(hazards.coastal_floods().contains(&plot));
        assert!(
            hazards
                .get_with_effect(plot, PlotEffects::FALLOUT)
                .is_none()
        );

        hazards.remove(&plot);
        assert!(hazards.get_with_effect(plot, PlotEffects::YIELD).is_none());
        hazards.insert(
            plot,
            HazardMetadata {
                fertility: Yields {
                    food: 100,
                    ..Yields::ZERO
                },
                ..Default::default()
            },
        );
        assert!(hazards.get_with_effect(plot, PlotEffects::YIELD).is_some());
        assert!(
            hazards
                .get_with_effect(plot, PlotEffects::FALLOUT)
                .is_none()
        );
        hazards.clear();
        assert!(hazards.get_with_effect(plot, PlotEffects::YIELD).is_none());
    }

    #[test]
    fn live_effect_reads_handle_serde_and_sparse_plot_ids() {
        let plot = PlotId(0);
        let sparse_plot = PlotId(u32::MAX);
        let entries = BTreeMap::from([
            (
                plot,
                HazardMetadata {
                    flooded: true,
                    submerged: true,
                    ..Default::default()
                },
            ),
            (
                sparse_plot,
                HazardMetadata {
                    fallout_until: 27,
                    ..Default::default()
                },
            ),
        ]);
        let saved = serde_json::to_vec(&entries).unwrap();
        let restored: HazardStore = serde_json::from_slice(&saved).unwrap();
        assert_eq!(serde_json::to_vec(&restored).unwrap(), saved);
        assert!(restored.get_with_effect(plot, PlotEffects::YIELD).is_none());
        assert_eq!(
            restored
                .get_with_effect(sparse_plot, PlotEffects::FALLOUT)
                .unwrap()
                .fallout_until,
            27
        );
    }
}
