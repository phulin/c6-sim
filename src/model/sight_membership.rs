use super::{Id, PlotId, Shared, bookkeeping::PlotBitmap};
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeSeq};
use std::{collections::BTreeSet, fmt, iter, ops::RangeInclusive};

/// A plot set with dense membership over the board and ordered exceptional IDs.
#[derive(Clone, Default)]
pub struct SightMembership {
    board: PlotBitmap,
    outside: BTreeSet<PlotId>,
    len: usize,
}

impl SightMembership {
    pub(crate) fn with_plot_count(plot_count: usize) -> Self {
        Self {
            board: PlotBitmap::new(plot_count),
            ..Self::default()
        }
    }

    pub(crate) fn from_bitmap(board: PlotBitmap, plots: Vec<PlotId>) -> Self {
        let outside: BTreeSet<_> = plots
            .into_iter()
            .filter(|plot| plot.index() >= board.domain_len())
            .collect();
        let len = board
            .words()
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum::<usize>()
            + outside.len();
        Self {
            board,
            outside,
            len,
        }
    }

    pub(crate) fn covers(&self, plot_count: usize) -> bool {
        self.board.domain_len() == plot_count
    }

    pub(crate) fn bind(&mut self, plot_count: usize) {
        if !self.covers(plot_count) {
            let mut next = Self::with_plot_count(plot_count);
            next.extend(self.iter());
            *self = next;
        }
    }

    pub(crate) fn board_word(&self, index: usize) -> u64 {
        self.board.words().get(index).copied().unwrap_or(0)
    }

    pub(crate) fn replace_board_word(&mut self, index: usize, bits: u64) {
        let previous = self.board_word(index);
        self.board.replace_word(index, bits);
        self.len -= previous.count_ones() as usize;
        self.len += self.board_word(index).count_ones() as usize;
    }

    pub(crate) fn union<'a>(plot_count: usize, sources: impl Iterator<Item = &'a Self>) -> Self {
        let mut union = Self::with_plot_count(plot_count);
        for source in sources {
            source.union_in_board(&mut union.board);
            if source.covers(plot_count) {
                union.outside.extend(source.outside.iter().copied());
            } else if let Ok(first_outside) = u32::try_from(plot_count) {
                union
                    .outside
                    .extend(source.range(PlotId(first_outside)..=PlotId(u32::MAX)));
            }
        }
        union.len = union
            .board
            .words()
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum::<usize>()
            + union.outside.len();
        union
    }

    pub(crate) fn union_in_board(&self, board: &mut PlotBitmap) {
        board.union_from(&self.board);
        for &plot in &self.outside {
            if board.insert(plot).is_none() {
                break;
            }
        }
    }

    #[inline]
    pub fn contains(&self, plot: &PlotId) -> bool {
        self.board
            .contains(*plot)
            .unwrap_or_else(|| self.outside.contains(plot))
    }

    #[inline]
    pub fn insert(&mut self, plot: PlotId) -> bool {
        let added = self
            .board
            .insert(plot)
            .unwrap_or_else(|| self.outside.insert(plot));
        self.len += usize::from(added);
        added
    }

    #[inline]
    pub fn remove(&mut self, plot: &PlotId) -> bool {
        let removed = self
            .board
            .remove(*plot)
            .unwrap_or_else(|| self.outside.remove(plot));
        self.len -= usize::from(removed);
        removed
    }

    pub fn clear(&mut self) {
        self.board.clear();
        self.outside.clear();
        self.len = 0;
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = PlotId> + '_ {
        self.board.ids().chain(self.outside.iter().copied())
    }

    pub fn first(&self) -> Option<PlotId> {
        self.iter().next()
    }

    pub fn last(&self) -> Option<PlotId> {
        self.outside.last().copied().or_else(|| {
            self.board
                .words()
                .iter()
                .enumerate()
                .rev()
                .find(|&(_, &word)| word != 0)
                .map(|(slot, &word)| {
                    PlotId::from_index(slot * 64 + 63 - word.leading_zeros() as usize)
                })
        })
    }

    pub(crate) fn range(&self, range: RangeInclusive<PlotId>) -> impl Iterator<Item = PlotId> + '_ {
        let first = range.start().index() / 64;
        let last = range.end().index() / 64;
        let dense = self.board.words().get(first..).unwrap_or_default();
        let word_count = if range.is_empty() {
            0
        } else {
            (last - first + 1).min(dense.len())
        };
        let sparse = (!range.is_empty()).then(|| self.outside.range(range.clone()));
        dense[..word_count]
            .iter()
            .copied()
            .enumerate()
            .flat_map(move |(slot, word)| Self::word_ids(first + slot, word))
            .filter(move |plot| range.contains(plot))
            .chain(sparse.into_iter().flatten().copied())
    }

    pub fn is_subset(&self, other: &Self) -> bool {
        self.len <= other.len && self.difference(other).next().is_none()
    }

    pub fn difference<'a>(&'a self, other: &'a Self) -> impl Iterator<Item = PlotId> + 'a {
        let same_domain = self.covers(other.board.domain_len());
        let dense = self.board.words().iter().zip(other.board.words());
        same_domain
            .then(|| {
                dense
                    .enumerate()
                    .flat_map(|(slot, (&before, &after))| Self::word_ids(slot, before & !after))
                    .chain(self.outside.difference(&other.outside).copied())
            })
            .into_iter()
            .flatten()
            .chain(
                (!same_domain)
                    .then(|| self.iter().filter(|plot| !other.contains(plot)))
                    .into_iter()
                    .flatten(),
            )
    }

    pub(crate) fn word_ids(slot: usize, mut bits: u64) -> impl Iterator<Item = PlotId> {
        iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let bit = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            Some(PlotId::from_index(slot * 64 + bit))
        })
    }
}

impl PartialEq for SightMembership {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len
            && if self.covers(other.board.domain_len()) {
                self.board.words() == other.board.words() && self.outside == other.outside
            } else {
                self.iter().eq(other.iter())
            }
    }
}

impl Eq for SightMembership {}

impl fmt::Debug for SightMembership {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.iter()).finish()
    }
}

impl Extend<PlotId> for SightMembership {
    fn extend<I: IntoIterator<Item = PlotId>>(&mut self, plots: I) {
        for plot in plots {
            self.insert(plot);
        }
    }
}

impl FromIterator<PlotId> for SightMembership {
    fn from_iter<I: IntoIterator<Item = PlotId>>(plots: I) -> Self {
        let mut set = Self::default();
        set.extend(plots);
        set
    }
}

impl From<BTreeSet<PlotId>> for SightMembership {
    fn from(outside: BTreeSet<PlotId>) -> Self {
        Self {
            board: PlotBitmap::default(),
            len: outside.len(),
            outside,
        }
    }
}

impl From<BTreeSet<PlotId>> for Shared<SightMembership> {
    fn from(plots: BTreeSet<PlotId>) -> Self {
        SightMembership::from(plots).into()
    }
}

impl<const N: usize> From<[PlotId; N]> for SightMembership {
    fn from(plots: [PlotId; N]) -> Self {
        plots.into_iter().collect()
    }
}

impl FromIterator<PlotId> for Shared<SightMembership> {
    fn from_iter<I: IntoIterator<Item = PlotId>>(plots: I) -> Self {
        SightMembership::from_iter(plots).into()
    }
}

impl<const N: usize> From<[PlotId; N]> for Shared<SightMembership> {
    fn from(plots: [PlotId; N]) -> Self {
        SightMembership::from(plots).into()
    }
}

impl Serialize for SightMembership {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.len))?;
        for plot in self.iter() {
            sequence.serialize_element(&plot)?;
        }
        sequence.end()
    }
}

impl<'de> Deserialize<'de> for SightMembership {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        BTreeSet::deserialize(deserializer).map(Self::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combines_bound_and_raw_sight_within_the_destination_board() {
        let p = PlotId;
        let mut smaller: SightMembership = [p(0), p(63), p(65), p(u32::MAX)].into();
        smaller.bind(64);
        let mut larger: SightMembership = [p(1), p(64), p(67), p(75)].into();
        larger.bind(80);
        let raw: SightMembership = [p(2), p(66), p(72)].into();

        let mut board = PlotBitmap::new(68);
        for membership in [&smaller, &larger, &raw] {
            membership.union_in_board(&mut board);
        }
        assert_eq!(
            board.ids().collect::<Vec<_>>(),
            [p(0), p(1), p(2), p(63), p(64), p(65), p(66), p(67)]
        );
        board.invert();
        assert!(board.ids().eq((3..63).map(p)));
    }

    #[test]
    fn binds_legacy_sets_and_keeps_order_at_dense_and_sparse_boundaries() {
        let p = PlotId;
        let plots = [p(0), p(63), p(64), p(65), p(92), p(u32::MAX)];
        let legacy = BTreeSet::from(plots);
        let wire = serde_json::to_vec(&legacy).unwrap();
        let mut decoded: SightMembership = serde_json::from_slice(&wire).unwrap();
        let raw = decoded.clone();
        decoded.bind(65);

        assert_eq!(decoded, raw);
        assert_eq!(decoded.iter().collect::<Vec<_>>(), plots);
        assert_eq!(
            decoded.range(p(63)..=p(92)).collect::<Vec<_>>(),
            plots[1..5]
        );
        assert_eq!(
            decoded.range(p(65)..=p(u32::MAX)).collect::<Vec<_>>(),
            plots[3..]
        );
        assert_eq!(decoded.range(p(92)..=p(65)).count(), 0);
        assert_eq!(decoded.first(), Some(p(0)));
        assert_eq!(decoded.last(), Some(p(u32::MAX)));
        assert_eq!(serde_json::to_vec(&decoded).unwrap(), wire);
        assert!(decoded.difference(&raw).next().is_none());

        let mut previous: Shared<SightMembership> = decoded.into();
        let previous_snapshot = previous.clone();
        assert!(!previous.insert(p(64)));
        assert!(previous.remove(&p(65)));
        assert!(previous.insert(p(17)));
        assert!(!previous.remove(&p(65)));
        assert_eq!(
            previous_snapshot.difference(&previous).collect::<Vec<_>>(),
            [p(65)]
        );
        assert_eq!(
            previous.difference(&previous_snapshot).collect::<Vec<_>>(),
            [p(17)]
        );
        assert_eq!(previous_snapshot.len(), legacy.len());
        previous.bind(92);
        assert_eq!(
            previous.difference(&previous_snapshot).collect::<Vec<_>>(),
            [p(17)]
        );
        previous.clear();
        assert!(previous.is_empty());
        assert_eq!(previous.iter().next(), None);
    }
}
