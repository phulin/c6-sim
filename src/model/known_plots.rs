use super::{Plot, PlotId, Shared};
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{MapAccess, Visitor},
    ser::SerializeMap,
};
use std::{
    collections::{BTreeMap, btree_map},
    fmt,
    iter::{Flatten, Map},
    ops::{Index, RangeInclusive},
    slice,
};

const PAGE_SIZE: u32 = u64::BITS;
const DIRECTORY_PLOTS: u32 = 8192;
const DIRECTORY_PAGES: usize = (DIRECTORY_PLOTS / PAGE_SIZE) as usize;

/// A player's authoritative remembered plots, shared with retained snapshots.
pub type KnownPlots = Shared<RememberedPlotMap>;

type Row = (PlotId, Plot);

/// An ordered plot map with compact copy-on-write pages for stock board IDs.
#[derive(Clone, Debug, Default)]
pub struct RememberedPlotMap {
    len: usize,
    pages: Vec<Option<Shared<Page>>>,
    // Custom boards and raw fixtures can use any PlotId without growing the directory.
    overflow: BTreeMap<PlotId, Plot>,
}

#[derive(Clone, Debug)]
struct Page {
    occupied: u64,
    rows: Vec<Row>,
}

impl Page {
    fn new() -> Self {
        Self {
            occupied: 0,
            rows: Vec::with_capacity(1),
        }
    }

    #[inline]
    fn rank(&self, bit: u64) -> usize {
        (self.occupied & (bit - 1)).count_ones() as usize
    }
}

#[inline]
fn page_index(plot: PlotId) -> usize {
    (plot.0 / PAGE_SIZE) as usize
}

#[inline]
fn page_bit(plot: PlotId) -> u64 {
    1 << (plot.0 % PAGE_SIZE)
}

fn entry((id, plot): &Row) -> (&PlotId, &Plot) {
    (id, plot)
}

type PageRows<'a> = fn(&'a Option<Shared<Page>>) -> slice::Iter<'a, Row>;
type Rows<'a> = Flatten<Map<slice::Iter<'a, Option<Shared<Page>>>, PageRows<'a>>>;
type Entry<'a> = (&'a PlotId, &'a Plot);
fn page_rows(slot: &Option<Shared<Page>>) -> slice::Iter<'_, Row> {
    slot.as_deref().map_or(&[][..], |page| &page.rows).iter()
}

/// Borrowed entries in ascending plot order.
pub struct KnownPlotIter<'a> {
    dense: Rows<'a>,
    overflow: btree_map::Iter<'a, PlotId, Plot>,
}

impl<'a> Iterator for KnownPlotIter<'a> {
    type Item = Entry<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        self.dense
            .next()
            .map(entry)
            .or_else(|| self.overflow.next())
    }
}

impl DoubleEndedIterator for KnownPlotIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.overflow
            .next_back()
            .or_else(|| self.dense.next_back().map(entry))
    }
}

impl RememberedPlotMap {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn get(&self, plot: &PlotId) -> Option<&Plot> {
        let index = page_index(*plot);
        if index >= DIRECTORY_PAGES {
            return self.overflow.get(plot);
        }
        let page = self.pages.get(index)?.as_deref()?;
        let bit = page_bit(*plot);
        if page.occupied & bit == 0 {
            return None;
        }
        page.rows.get(page.rank(bit)).map(|row| &row.1)
    }

    #[inline]
    pub fn contains_key(&self, plot: &PlotId) -> bool {
        let index = page_index(*plot);
        if index >= DIRECTORY_PAGES {
            return self.overflow.contains_key(plot);
        }
        self.pages
            .get(index)
            .and_then(Option::as_deref)
            .is_some_and(|page| page.occupied & page_bit(*plot) != 0)
    }

    pub fn get_mut(&mut self, plot: &PlotId) -> Option<&mut Plot> {
        let index = page_index(*plot);
        if index >= DIRECTORY_PAGES {
            return self.overflow.get_mut(plot);
        }
        let page = self.pages.get_mut(index)?.as_mut()?;
        let bit = page_bit(*plot);
        if page.occupied & bit == 0 {
            return None;
        }
        let offset = page.rank(bit);
        Some(&mut page.rows[offset].1)
    }

    #[inline]
    pub fn insert(&mut self, plot: PlotId, tile: Plot) -> Option<Plot> {
        let index = page_index(plot);
        if index >= DIRECTORY_PAGES {
            let previous = self.overflow.insert(plot, tile);
            self.len += usize::from(previous.is_none());
            return previous;
        }
        if index >= self.pages.len() {
            self.pages.resize_with(index + 1, || None);
        }
        let page = self.pages[index].get_or_insert_with(|| Page::new().into());
        let bit = page_bit(plot);
        let offset = page.rank(bit);
        if page.occupied & bit == 0 {
            let page = &mut **page;
            page.rows.insert(offset, (plot, tile));
            page.occupied |= bit;
            self.len += 1;
            None
        } else {
            Some(std::mem::replace(&mut page.rows[offset].1, tile))
        }
    }

    pub fn remove(&mut self, plot: &PlotId) -> Option<Plot> {
        let index = page_index(*plot);
        if index >= DIRECTORY_PAGES {
            let previous = self.overflow.remove(plot);
            self.len -= usize::from(previous.is_some());
            return previous;
        }
        let slot = self.pages.get_mut(index)?;
        let page = slot.as_mut()?;
        let bit = page_bit(*plot);
        if page.occupied & bit == 0 {
            return None;
        }
        let offset = page.rank(bit);
        let page = &mut **page;
        let (_, removed) = page.rows.remove(offset);
        page.occupied &= !bit;
        if page.occupied == 0 {
            *slot = None;
        }
        self.len -= 1;
        Some(removed)
    }

    pub fn clear(&mut self) {
        self.pages.clear();
        self.overflow.clear();
        self.len = 0;
    }

    pub fn entry(&mut self, plot: PlotId) -> KnownPlotEntry<'_> {
        KnownPlotEntry { map: self, plot }
    }

    pub fn iter(&self) -> KnownPlotIter<'_> {
        KnownPlotIter {
            dense: self.pages.iter().map(page_rows as PageRows<'_>).flatten(),
            overflow: self.overflow.iter(),
        }
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &PlotId> {
        self.iter().map(|(id, _)| id)
    }

    pub fn values(&self) -> impl DoubleEndedIterator<Item = &Plot> {
        self.iter().map(|(_, tile)| tile)
    }

    pub fn values_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut Plot> {
        self.pages
            .iter_mut()
            .flatten()
            .flat_map(|page| page.rows.iter_mut().map(|(_, tile)| tile))
            .chain(self.overflow.values_mut())
    }

    pub fn last_key_value(&self) -> Option<(&PlotId, &Plot)> {
        self.iter().next_back()
    }

    pub fn range(
        &self,
        range: RangeInclusive<PlotId>,
    ) -> impl DoubleEndedIterator<Item = (&PlotId, &Plot)> {
        let (first, last) = range.into_inner();
        assert!(first <= last, "range start exceeds range end");
        let start = page_index(first).min(self.pages.len());
        let end = (page_index(last) + 1).min(self.pages.len());
        let dense = self.pages[start..end]
            .iter()
            .flatten()
            .flat_map(move |page| {
                let start = page.rows.partition_point(|(id, _)| *id < first);
                let end = page.rows.partition_point(|(id, _)| *id <= last);
                page.rows[start..end].iter().map(entry)
            });
        let overflow = (last.0 >= DIRECTORY_PLOTS)
            .then(|| {
                self.overflow
                    .range(first.max(PlotId(DIRECTORY_PLOTS))..=last)
            })
            .into_iter()
            .flatten();
        dense.chain(overflow)
    }
}

/// Mutable access to a remembered row with lazy insertion for missing plots.
pub struct KnownPlotEntry<'a> {
    map: &'a mut RememberedPlotMap,
    plot: PlotId,
}

impl<'a> KnownPlotEntry<'a> {
    pub fn or_insert_with(self, default: impl FnOnce() -> Plot) -> &'a mut Plot {
        if !self.map.contains_key(&self.plot) {
            self.map.insert(self.plot, default());
        }
        self.map.get_mut(&self.plot).expect("remembered entry")
    }

    pub fn or_default(self) -> &'a mut Plot {
        self.or_insert_with(Plot::default)
    }
}

impl Index<&PlotId> for RememberedPlotMap {
    type Output = Plot;

    fn index(&self, plot: &PlotId) -> &Self::Output {
        self.get(plot).expect("no entry found for key")
    }
}

impl PartialEq for RememberedPlotMap {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl<'a> IntoIterator for &'a RememberedPlotMap {
    type Item = Entry<'a>;
    type IntoIter = KnownPlotIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a KnownPlots {
    type Item = Entry<'a>;
    type IntoIter = KnownPlotIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl Extend<Row> for RememberedPlotMap {
    fn extend<T: IntoIterator<Item = Row>>(&mut self, iter: T) {
        for (plot, tile) in iter {
            self.insert(plot, tile);
        }
    }
}

impl FromIterator<Row> for KnownPlots {
    fn from_iter<T: IntoIterator<Item = Row>>(iter: T) -> Self {
        let mut map = RememberedPlotMap::default();
        map.extend(iter);
        map.into()
    }
}

impl From<BTreeMap<PlotId, Plot>> for KnownPlots {
    fn from(map: BTreeMap<PlotId, Plot>) -> Self {
        map.into_iter().collect()
    }
}

impl Serialize for RememberedPlotMap {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (plot, tile) in self {
            map.serialize_entry(plot, tile)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for RememberedPlotMap {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RememberedPlotsVisitor;
        impl<'de> Visitor<'de> for RememberedPlotsVisitor {
            type Value = RememberedPlotMap;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut entries: M) -> Result<Self::Value, M::Error> {
                let mut plots = RememberedPlotMap::default();
                while let Some((plot, tile)) = entries.next_entry()? {
                    plots.insert(plot, tile);
                }
                Ok(plots)
            }
        }
        deserializer.deserialize_map(RememberedPlotsVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Player;

    fn plot(appeal: i16) -> Plot {
        Plot {
            appeal,
            ..Plot::default()
        }
    }

    #[test]
    fn remembered_plots_match_ordered_map_across_pages_and_overflow() {
        let ids = [u32::MAX, 66, 8192, 8191, 63, 0, 64, 130, 8194].map(PlotId);
        let [highest, _, _, boundary, _, _, inserted, _, _] = ids;
        let mut control = BTreeMap::new();
        let mut known = KnownPlots::default();
        for (appeal, id) in ids.into_iter().enumerate() {
            let tile = plot(appeal as i16);
            assert_eq!(known.insert(id, tile.clone()), control.insert(id, tile));
        }
        for id in [inserted, highest] {
            assert_eq!(known.insert(id, plot(77)), control.insert(id, plot(77)));
            assert!(known.contains_key(&id));
            assert_eq!(known[&id], control[&id]);
        }
        assert_eq!(known.remove(&boundary), control.remove(&boundary));
        assert!(!known.contains_key(&boundary));
        assert_eq!(known.get_mut(&boundary), None);
        assert_eq!(known.remove(&boundary), None);
        assert_eq!(known.len(), control.len());
        assert_eq!(known.last_key_value(), control.last_key_value());
        assert!(known.iter().eq(control.iter()));
        assert!(known.keys().rev().eq(control.keys().rev()));
        assert!(
            known
                .range(PlotId(64)..=PlotId(8194))
                .rev()
                .eq(control.range(PlotId(64)..=PlotId(8194)).rev())
        );
        assert!(known.range(boundary..=boundary).next().is_none());
        assert!(
            known
                .range(highest..=highest)
                .eq(control.range(highest..=highest))
        );
        for (candidate, expected) in known.values_mut().zip(control.values_mut()) {
            assert_eq!(candidate, expected);
            candidate.appeal += 1;
            expected.appeal += 1;
        }
        assert_eq!(known, control.into());
    }

    #[test]
    fn remembered_plots_copy_only_pages_mutated_after_snapshot() {
        let [a, b, later, overflow] = [8, 32, 66, u32::MAX].map(PlotId);
        let mut player = Player::default();
        assert!(player.known_plots.is_empty());
        player.known_plots.entry(overflow).or_default();
        assert!(player.known_plots.pages.is_empty());
        player
            .known_plots
            .extend([(a, plot(1)), (b, plot(2)), (later, plot(3))]);
        let retained = player.clone();

        player
            .known_plots
            .entry(a)
            .or_insert_with(|| panic!("existing row"))
            .appeal = 9;
        assert_eq!(retained.known_plots[&a].appeal, 1);
        assert_eq!(player.known_plots[&a].appeal, 9);
        assert!(!std::ptr::eq(
            &player.known_plots[&b],
            &retained.known_plots[&b]
        ));
        assert!(std::ptr::eq(
            &player.known_plots[&later],
            &retained.known_plots[&later]
        ));
        player.known_plots.remove(&later);
        assert!(player.known_plots.pages[page_index(later)].is_none());
        assert!(retained.known_plots.contains_key(&later));

        let reconstructed: KnownPlots = [b, a, overflow]
            .into_iter()
            .map(|id| (id, player.known_plots[&id].clone()))
            .collect();
        assert_eq!(reconstructed, player.known_plots);
        player.known_plots.clear();
        assert!(player.known_plots.is_empty());
        assert_eq!(retained.known_plots.len(), 4);
    }

    #[test]
    fn remembered_plots_keep_numeric_json_order_and_last_duplicate() {
        let rows = [
            (PlotId(8192), plot(4)),
            (PlotId(10), plot(3)),
            (PlotId(2), plot(2)),
        ];
        let control = BTreeMap::from(rows.clone());
        let known: KnownPlots = rows.into_iter().collect();
        assert_eq!(
            serde_json::to_string(&known).unwrap(),
            serde_json::to_string(&control).unwrap(),
        );
        let original = serde_json::to_string(&plot(9)).unwrap();
        let replacement = serde_json::to_string(&plot(12)).unwrap();
        let duplicate = format!(
            r#"{{"2":{original},"8192":{original},"2":{replacement},"8192":{replacement}}}"#
        );
        let actual: KnownPlots = serde_json::from_str(&duplicate).unwrap();
        let expected: BTreeMap<PlotId, Plot> = serde_json::from_str(&duplicate).unwrap();
        assert_eq!(actual, expected.into());
        assert_eq!(actual[&PlotId(2)], plot(12));
        assert_eq!(actual[&PlotId(8192)], plot(12));
        assert_eq!(serde_json::to_string(&KnownPlots::default()).unwrap(), "{}");
    }
}
