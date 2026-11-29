use super::{PlotId, Shared, UnitId};
use std::{
    collections::{BTreeMap, btree_map},
    slice,
};

const PLOTS_PER_PAGE: u32 = u64::BITS;
const DIRECTORY_PAGES: u32 = u128::BITS;
const DIRECTORY_PLOTS: u32 = DIRECTORY_PAGES * PLOTS_PER_PAGE;

/// The placed units at each plot, with ordered sparse storage for larger plot IDs.
#[derive(Clone, Debug, Default)]
pub(crate) struct UnitPlotRoster {
    len: usize,
    occupied_pages: u128,
    pages: Vec<Option<Shared<PlotPage>>>,
    overflow: BTreeMap<PlotId, Residents>,
}

#[derive(Clone, Debug, Default)]
struct PlotPage {
    occupied: u64,
    residents: Vec<Residents>,
}

impl PlotPage {
    fn rank(&self, bit: u64) -> usize {
        (self.occupied & (bit - 1)).count_ones() as usize
    }
}

#[derive(Clone, Debug)]
enum Residents {
    Single(UnitId),
    Pair([UnitId; 2]),
    Stack(Shared<Vec<UnitId>>),
}

impl Residents {
    fn ids(&self) -> &[UnitId] {
        match self {
            Self::Single(id) => slice::from_ref(id),
            Self::Pair(ids) => ids,
            Self::Stack(ids) => ids,
        }
    }

    fn insert(&mut self, id: UnitId) {
        match self {
            Self::Single(other) => {
                if id != *other {
                    *self = Self::Pair([id.min(*other), id.max(*other)]);
                }
            }
            Self::Pair(ids) => {
                if let Err(index) = ids.binary_search(&id) {
                    let mut stack = Vec::with_capacity(4);
                    stack.extend_from_slice(ids);
                    stack.insert(index, id);
                    *self = Self::Stack(stack.into());
                }
            }
            Self::Stack(ids) => {
                if let Err(index) = ids.binary_search(&id) {
                    ids.insert(index, id);
                }
            }
        }
    }

    /// Returns whether the plot lost its last resident.
    fn remove(&mut self, id: UnitId) -> bool {
        match self {
            Self::Single(other) => return id == *other,
            Self::Pair(ids) => {
                if let Ok(index) = ids.binary_search(&id) {
                    *self = Self::Single(ids[1 - index]);
                }
            }
            Self::Stack(ids) => {
                if let Ok(index) = ids.binary_search(&id) {
                    if ids.len() == 3 {
                        let mut other = ids.iter().copied().filter(|&resident| resident != id);
                        *self = Self::Pair([other.next().unwrap(), other.next().unwrap()]);
                    } else {
                        ids.remove(index);
                    }
                }
            }
        }
        false
    }
}

impl UnitPlotRoster {
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(crate) fn get(&self, plot: PlotId) -> Option<&[UnitId]> {
        let page_index = plot.0 / PLOTS_PER_PAGE;
        if page_index >= DIRECTORY_PAGES {
            return self.overflow.get(&plot).map(Residents::ids);
        }
        let page = self.pages.get(page_index as usize)?.as_deref()?;
        let bit = 1 << (plot.0 % PLOTS_PER_PAGE);
        (page.occupied & bit != 0).then(|| page.residents[page.rank(bit)].ids())
    }

    /// Returns whether this is the first resident of the plot.
    pub(super) fn insert(&mut self, plot: PlotId, id: UnitId) -> bool {
        let page_index = plot.0 / PLOTS_PER_PAGE;
        if page_index >= DIRECTORY_PAGES {
            return match self.overflow.entry(plot) {
                btree_map::Entry::Occupied(mut entry) => {
                    entry.get_mut().insert(id);
                    false
                }
                btree_map::Entry::Vacant(entry) => {
                    entry.insert(Residents::Single(id));
                    self.len += 1;
                    true
                }
            };
        }

        let page_index = page_index as usize;
        if page_index >= self.pages.len() {
            self.pages.resize_with(page_index + 1, || None);
        }
        let page: &mut PlotPage = self.pages[page_index].get_or_insert_with(Shared::default);
        let bit = 1 << (plot.0 % PLOTS_PER_PAGE);
        let rank = page.rank(bit);
        if page.occupied & bit != 0 {
            page.residents[rank].insert(id);
            return false;
        }
        page.residents.insert(rank, Residents::Single(id));
        page.occupied |= bit;
        self.occupied_pages |= 1 << page_index;
        self.len += 1;
        true
    }

    /// Returns whether the plot lost its last resident.
    pub(super) fn remove(&mut self, plot: PlotId, id: UnitId) -> bool {
        let page_index = plot.0 / PLOTS_PER_PAGE;
        if page_index >= DIRECTORY_PAGES {
            if let btree_map::Entry::Occupied(mut entry) = self.overflow.entry(plot)
                && entry.get_mut().remove(id)
            {
                entry.remove();
                self.len -= 1;
                return true;
            }
            return false;
        }

        let Some(page) = self
            .pages
            .get_mut(page_index as usize)
            .and_then(Option::as_mut)
        else {
            return false;
        };
        let bit = 1 << (plot.0 % PLOTS_PER_PAGE);
        if page.occupied & bit == 0 {
            return false;
        }
        let page: &mut PlotPage = page;
        let rank = page.rank(bit);
        if !page.residents[rank].remove(id) {
            return false;
        }
        page.residents.remove(rank);
        page.occupied &= !bit;
        if page.occupied == 0 {
            // Keep the allocation for later arrivals at these nearby plots.
            self.occupied_pages &= !(1 << page_index);
        }
        self.len -= 1;
        true
    }

    pub(crate) fn bounds(&self) -> Option<(PlotId, PlotId)> {
        let first_page = self.occupied_pages.trailing_zeros();
        if first_page == DIRECTORY_PAGES {
            return Some((
                *self.overflow.first_key_value()?.0,
                *self.overflow.last_key_value()?.0,
            ));
        }
        let first = self.pages[first_page as usize].as_deref().unwrap();
        let first = PlotId(first_page * PLOTS_PER_PAGE + first.occupied.trailing_zeros());
        let last = self.overflow.last_key_value().map_or_else(
            || {
                let last_page = DIRECTORY_PAGES - 1 - self.occupied_pages.leading_zeros();
                let last = self.pages[last_page as usize].as_deref().unwrap();
                PlotId(
                    last_page * PLOTS_PER_PAGE + PLOTS_PER_PAGE - 1 - last.occupied.leading_zeros(),
                )
            },
            |(&plot, _)| plot,
        );
        Some((first, last))
    }

    #[inline]
    pub(crate) fn range(
        &self,
        first: PlotId,
        last: PlotId,
    ) -> impl Iterator<Item = (PlotId, &[UnitId])> {
        assert!(first <= last, "range start exceeds range end");
        let first_page = first.0 / PLOTS_PER_PAGE;
        let last_page = last.0 / PLOTS_PER_PAGE;
        let mut pages = 0;
        if first_page < DIRECTORY_PAGES {
            pages = self.occupied_pages & (u128::MAX << first_page);
            if last_page < DIRECTORY_PAGES {
                pages &= u128::MAX >> (DIRECTORY_PAGES - 1 - last_page);
            }
        }

        PlotRange {
            directory: &self.pages,
            pages,
            first,
            last,
            page_start: 0,
            plots: 0,
            residents: [].iter(),
            overflow: (last.0 >= DIRECTORY_PLOTS && !self.overflow.is_empty()).then(|| {
                self.overflow
                    .range(first.max(PlotId(DIRECTORY_PLOTS))..=last)
            }),
        }
    }
}

struct PlotRange<'a> {
    directory: &'a [Option<Shared<PlotPage>>],
    pages: u128,
    first: PlotId,
    last: PlotId,
    page_start: u32,
    plots: u64,
    residents: slice::Iter<'a, Residents>,
    overflow: Option<btree_map::Range<'a, PlotId, Residents>>,
}

impl<'a> Iterator for PlotRange<'a> {
    type Item = (PlotId, &'a [UnitId]);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        while self.plots == 0 {
            if self.pages == 0 {
                return self
                    .overflow
                    .as_mut()?
                    .next()
                    .map(|(&plot, residents)| (plot, residents.ids()));
            }
            let page_index = self.pages.trailing_zeros();
            self.pages &= self.pages - 1;
            let page = self.directory[page_index as usize].as_deref().unwrap();
            self.page_start = page_index * PLOTS_PER_PAGE;
            let mut plots = page.occupied;
            let mut start = 0;
            if page_index == self.first.0 / PLOTS_PER_PAGE {
                let bit = 1 << (self.first.0 % PLOTS_PER_PAGE);
                start = page.rank(bit);
                plots &= !(bit - 1);
            }
            if page_index == self.last.0 / PLOTS_PER_PAGE {
                plots &= u64::MAX >> (PLOTS_PER_PAGE - 1 - self.last.0 % PLOTS_PER_PAGE);
            }
            self.plots = plots;
            self.residents = page.residents[start..].iter();
        }

        let plot = PlotId(self.page_start + self.plots.trailing_zeros());
        self.plots &= self.plots - 1;
        Some((plot, self.residents.next().unwrap().ids()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plot_roster_ranges_keep_stable_residents_across_pages_and_high_ids() {
        let mut roster = UnitPlotRoster::default();
        let plots = [
            0,
            3,
            63,
            64,
            67,
            DIRECTORY_PLOTS - 1,
            DIRECTORY_PLOTS,
            u32::MAX,
        ]
        .map(PlotId);
        let resident = |plot: PlotId| UnitId(plot.0 / 2 + 10);
        assert_eq!(roster.bounds(), None);
        for plot in plots.into_iter().rev() {
            assert!(roster.insert(plot, resident(plot)));
            assert!(!roster.insert(plot, UnitId(u32::MAX)));
            assert!(!roster.insert(plot, UnitId(4)));
            assert!(!roster.insert(plot, resident(plot)));
        }
        let mut fork = roster.clone();
        for plot in plots {
            assert_eq!(
                roster.get(plot),
                Some(&[UnitId(4), resident(plot), UnitId(u32::MAX)][..])
            );
            assert!(!fork.remove(plot, UnitId(0)));
            assert!(!fork.remove(plot, resident(plot)));
            assert!(!fork.remove(plot, UnitId(4)));
            assert!(fork.remove(plot, UnitId(u32::MAX)));
            assert_eq!(fork.get(plot), None);
        }
        assert_eq!(roster.len(), plots.len());
        assert_eq!(roster.bounds(), Some((plots[0], plots[7])));
        for first in [
            PlotId(1),
            plots[2],
            PlotId(65),
            plots[5],
            plots[6],
            plots[7],
        ] {
            for last in [plots[2], plots[3], plots[4], plots[5], plots[6], plots[7]] {
                if first <= last {
                    assert_eq!(
                        roster
                            .range(first, last)
                            .map(|(plot, ids)| (plot, ids.to_vec()))
                            .collect::<Vec<_>>(),
                        plots
                            .into_iter()
                            .filter(|&plot| first <= plot && plot <= last)
                            .map(|plot| (plot, vec![UnitId(4), resident(plot), UnitId(u32::MAX)]))
                            .collect::<Vec<_>>()
                    );
                }
            }
        }
        assert_eq!(fork.len(), 0);
        assert_eq!(fork.bounds(), None);
        assert_eq!(fork.range(PlotId(0), PlotId(u32::MAX)).next(), None);
        assert!(fork.insert(plots[7], UnitId(0)));
        assert_eq!(fork.bounds(), Some((plots[7], plots[7])));
    }
}
