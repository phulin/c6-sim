use crate::ids::PlotId;
use std::{cell::RefCell, collections::BTreeMap, num::NonZeroU32, ops::Index};

// Keep unusually large custom maps proportional to the visited area.
const MAX_DENSE_PLOTS: usize = 16_384;
const POOLED_INDICES: usize = 5;

type PlotIndex = Vec<Option<NonZeroU32>>;

thread_local! {
    // Values can borrow the current game. Only the cleared indices are reused.
    static PLOT_INDICES: RefCell<Vec<PlotIndex>> = const { RefCell::new(Vec::new()) };
}

/// Lazily populated plot entries, independent of the order in which they are visited.
pub(super) enum PlotCache<T> {
    Dense(DensePlotCache<T>),
    Sparse(BTreeMap<PlotId, T>),
}

pub(super) struct DensePlotCache<T> {
    index: PlotIndex,
    entries: Vec<(PlotId, T)>,
}

impl<T> PlotCache<T> {
    pub(super) fn new(plot_count: usize) -> Self {
        if plot_count > MAX_DENSE_PLOTS {
            return Self::Sparse(BTreeMap::new());
        }
        let mut index = PLOT_INDICES
            .with(|pool| pool.borrow_mut().pop())
            .unwrap_or_default();
        if index.len() < plot_count {
            index.resize(plot_count, None);
        }
        Self::Dense(DensePlotCache {
            index,
            entries: Vec::new(),
        })
    }

    pub(super) fn len(&self) -> usize {
        match self {
            Self::Dense(cache) => cache.entries.len(),
            Self::Sparse(cache) => cache.len(),
        }
    }

    pub(super) fn get(&self, plot: PlotId) -> Option<&T> {
        match self {
            Self::Dense(cache) => {
                let slot = cache.index[plot.0 as usize]?;
                Some(&cache.entries[slot.get() as usize - 1].1)
            }
            Self::Sparse(cache) => cache.get(&plot),
        }
    }

    pub(super) fn get_mut(&mut self, plot: PlotId) -> Option<&mut T> {
        match self {
            Self::Dense(cache) => {
                let slot = cache.index[plot.0 as usize]?;
                Some(&mut cache.entries[slot.get() as usize - 1].1)
            }
            Self::Sparse(cache) => cache.get_mut(&plot),
        }
    }

    pub(super) fn get_or_insert_with(&mut self, plot: PlotId, make: impl FnOnce() -> T) -> &mut T {
        match self {
            Self::Dense(cache) => {
                let slot = &mut cache.index[plot.0 as usize];
                let index = match *slot {
                    Some(index) => index,
                    None => {
                        cache.entries.push((plot, make()));
                        let index = NonZeroU32::new(cache.entries.len() as u32).unwrap();
                        *slot = Some(index);
                        index
                    }
                };
                &mut cache.entries[index.get() as usize - 1].1
            }
            Self::Sparse(cache) => cache.entry(plot).or_insert_with(make),
        }
    }

    pub(super) fn insert(&mut self, plot: PlotId, value: T) {
        if let Some(old) = self.get_mut(plot) {
            *old = value;
        } else {
            self.get_or_insert_with(plot, || value);
        }
    }
}

impl<T> Index<PlotId> for PlotCache<T> {
    type Output = T;

    fn index(&self, plot: PlotId) -> &T {
        self.get(plot).expect("populated route plot")
    }
}

impl<T> Drop for DensePlotCache<T> {
    fn drop(&mut self) {
        for &(plot, _) in &self.entries {
            self.index[plot.0 as usize] = None;
        }
        let _ = PLOT_INDICES.try_with(|pool| {
            let mut pool = pool.borrow_mut();
            if pool.len() < POOLED_INDICES {
                pool.push(std::mem::take(&mut self.index));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recycled_index_does_not_reuse_previous_search_values() {
        let plot = PlotId(17);
        {
            let mut cache = PlotCache::new(20);
            cache.insert(PlotId(3), Some(10));
            cache.insert(plot, None);
            assert_eq!(cache.get(plot), Some(&None));
        }
        let mut cache = PlotCache::new(32);
        cache.insert(plot, Some(20));
        assert_eq!(cache[plot], Some(20));
        assert_eq!(cache.get(PlotId(3)), None);
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn dense_and_sparse_caches_keep_replaced_and_empty_values() {
        for plot_count in [MAX_DENSE_PLOTS, MAX_DENSE_PLOTS + 1] {
            let mut cache = PlotCache::new(plot_count);
            let plot = PlotId(plot_count as u32 - 1);
            assert_eq!(*cache.get_or_insert_with(plot, || None), None::<u8>);
            assert_eq!(
                *cache.get_or_insert_with(plot, || panic!("already cached")),
                None
            );
            cache.insert(plot, Some(3));
            *cache.get_mut(plot).unwrap() = Some(4);
            assert_eq!(cache[plot], Some(4));
            assert_eq!(cache.len(), 1);
        }
    }
}
