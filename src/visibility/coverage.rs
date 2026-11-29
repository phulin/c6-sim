//! Combine frozen base sight and private city-center sight for one observer.
use crate::{
    ids::{Id, PlayerId, PlotId},
    model::{Shared, SightMembership},
};
use std::collections::BTreeMap;

type Plots = Shared<SightMembership>;

#[derive(Default)]
pub(super) struct PlotChanges {
    pub(super) gained: Vec<PlotId>,
    pub(super) lost: Vec<PlotId>,
}

impl PlotChanges {
    fn between(previous: &SightMembership, next: &SightMembership) -> Self {
        let mut changes = Self::default();
        if !std::ptr::eq(previous, next) {
            changes.gained.extend(next.difference(previous));
            changes.lost.extend(previous.difference(next));
        }
        changes
    }

    fn record_word(&mut self, word: usize, before: u64, after: u64) {
        let changed = before ^ after;
        self.gained
            .extend(SightMembership::word_ids(word, changed & after));
        self.lost
            .extend(SightMembership::word_ids(word, changed & before));
    }

    fn is_empty(&self) -> bool {
        self.gained.is_empty() && self.lost.is_empty()
    }
}

/// Keep plots whose contribution counts crossed zero an odd number of times.
pub(super) fn retain_sight_crossings(plots: &mut Vec<PlotId>) {
    plots.sort_unstable();
    let mut start = 0;
    let mut kept = 0;
    while let Some(&plot) = plots.get(start) {
        let mut end = start + 1;
        while plots.get(end) == Some(&plot) {
            end += 1;
        }
        if (end - start) % 2 != 0 {
            plots[kept] = plot;
            kept += 1;
        }
        start = end;
    }
    plots.truncate(kept);
}

#[derive(Debug, Default)]
pub(super) struct UntrackedCoverage(BTreeMap<PlayerId, Plots>);

impl UntrackedCoverage {
    pub(super) fn retain(&mut self, mut live: impl FnMut(PlayerId) -> bool) {
        self.0.retain(|&actor, _| live(actor));
    }

    pub(super) fn remember(&mut self, actor: PlayerId, visible: &Plots) {
        if !self.uses_visible(actor, visible) {
            self.0.insert(actor, visible.clone());
        }
    }

    pub(super) fn uses_visible(&self, actor: PlayerId, visible: &Plots) -> bool {
        self.0
            .get(&actor)
            .is_some_and(|prior| std::ptr::eq(&**prior, &**visible))
    }
}

#[derive(Default)]
pub(super) struct DirtyWords {
    words: Vec<(usize, u64)>,
    outside: Vec<PlotId>,
}

impl DirtyWords {
    pub(super) fn extend(&mut self, plots: &[PlotId], plot_count: usize) {
        let dense = plots.partition_point(|plot| plot.index() < plot_count);
        self.words
            .extend(plots[..dense].iter().map(|plot| (plot.index() / 64, 0)));
        self.outside.extend_from_slice(&plots[dense..]);
    }

    pub(super) fn publish<'a>(
        mut self,
        previous: &Plots,
        own: &Plots,
        mut shared: impl Iterator<Item = &'a SightMembership>,
    ) -> (Plots, PlotChanges) {
        self.words.sort_unstable_by_key(|&(word, _)| word);
        self.words.dedup_by_key(|(word, _)| *word);
        self.outside.sort_unstable();
        self.outside.dedup();
        let mut changes = PlotChanges::default();
        if self.words.is_empty() && self.outside.is_empty() {
            return (previous.clone(), changes);
        }

        let first = shared.next();
        let mut outside: Vec<_> = self.outside.iter().map(|plot| own.contains(plot)).collect();
        for (word, bits) in &mut self.words {
            *bits = own.board_word(*word);
        }
        for source in first.into_iter().chain(shared) {
            for (word, bits) in &mut self.words {
                *bits |= source.board_word(*word);
            }
            for (plot, seen) in self.outside.iter().zip(&mut outside) {
                *seen |= source.contains(plot);
            }
        }

        let mut next = previous.clone();
        for (word, after) in self.words {
            let before = previous.board_word(word);
            if before != after {
                changes.record_word(word, before, after);
                if first.is_some() {
                    next.replace_board_word(word, after);
                }
            }
        }
        for (plot, seen) in self.outside.into_iter().zip(outside) {
            match (previous.contains(&plot), seen) {
                (false, true) => {
                    changes.gained.push(plot);
                    if first.is_some() {
                        next.insert(plot);
                    }
                }
                (true, false) => {
                    changes.lost.push(plot);
                    if first.is_some() {
                        next.remove(&plot);
                    }
                }
                _ => {}
            }
        }
        if first.is_none() && !changes.is_empty() {
            next = own.clone();
        }
        (next, changes)
    }
}

pub(super) fn publish_full<'a>(
    plot_count: usize,
    previous: &Plots,
    own: &'a Plots,
    mut shared: impl Iterator<Item = &'a SightMembership>,
) -> (Plots, PlotChanges) {
    let next = if let Some(first) = shared.next() {
        SightMembership::union(plot_count, [&**own, first].into_iter().chain(shared)).into()
    } else {
        own.clone()
    };
    let changes = PlotChanges::between(previous, &next);
    if changes.is_empty() {
        (previous.clone(), changes)
    } else {
        (next, changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn membership(plots: impl IntoIterator<Item = u32>, plot_count: usize) -> Plots {
        let mut membership = SightMembership::with_plot_count(plot_count);
        membership.extend(plots.into_iter().map(PlotId));
        membership.into()
    }

    #[test]
    fn overlapping_dirty_words_keep_sight_until_the_last_source_withdraws() {
        let count = 129;
        let own = membership([2, 63, 65, u32::MAX], count);
        let ally = membership([2, 64, 128, 131], count);
        let first_center = membership([63, 64, 128], count);
        let second_center = membership([64, 128, u32::MAX], count);
        let previous = publish_full(
            count,
            &Plots::default(),
            &own,
            [&*ally, &*first_center, &*second_center].into_iter(),
        )
        .0;

        let own = membership([1, 65, 70], count);
        let ally = membership([2, 64, 128, 132], count);
        let first_center = membership([], count);
        let mut dirty = DirtyWords::default();
        dirty.extend(&[1, 2, 63, 70, u32::MAX].map(PlotId), count);
        dirty.extend(&[131, 132].map(PlotId), count);
        dirty.extend(&[63, 64, 128].map(PlotId), count);

        let shared = [&*ally, &*first_center, &*second_center];
        let (local, changes) = dirty.publish(&previous, &own, shared.into_iter());
        let (full, _) = publish_full(count, &previous, &own, shared.into_iter());
        assert_eq!(local, full);
        assert_eq!(local.len(), 8);
        assert_eq!(changes.gained, [1, 70, 132].map(PlotId));
        assert_eq!(changes.lost, [63, 131].map(PlotId));

        let empty = membership([], count);
        let mut dirty = DirtyWords::default();
        dirty.extend(&[64, 128, u32::MAX].map(PlotId), count);
        let (local, changes) = dirty.publish(&local, &own, [&*ally, &*empty].into_iter());
        assert_eq!(changes.lost, [PlotId(u32::MAX)]);
        assert!(local.contains(&PlotId(128)));
    }

    #[test]
    fn equal_reconstruction_keeps_the_published_identity() {
        let count = 65;
        let previous: Plots = [PlotId(64), PlotId(u32::MAX)].into();
        let own = membership([64], count);
        let ally = membership([u32::MAX], count);
        let (repaired, changes) = publish_full(count, &previous, &own, std::iter::once(&*ally));
        assert!(changes.is_empty());
        assert!(std::ptr::eq(&*repaired, &*previous));

        let mut dirty = DirtyWords::default();
        dirty.extend(&[PlotId(64)], count);
        let bound = membership([64, u32::MAX], count);
        let (equal, changes) = dirty.publish(&bound, &own, std::iter::once(&*ally));
        assert!(changes.is_empty());
        assert!(std::ptr::eq(&*equal, &*bound));

        let own = membership([0], count);
        let mut dirty = DirtyWords::default();
        dirty.extend(&[0, 64, u32::MAX].map(PlotId), count);
        let (lone, changes) = dirty.publish(&bound, &own, std::iter::empty());
        assert!(std::ptr::eq(&*lone, &*own));
        assert_eq!(changes.gained, [PlotId(0)]);
        assert_eq!(changes.lost, [PlotId(64), PlotId(u32::MAX)]);
    }
}
