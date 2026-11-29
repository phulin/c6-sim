use crate::ids::Id;
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    marker::PhantomData,
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StoreRevision(u64);

#[derive(Debug, Default)]
pub(crate) struct StoreRevisionState(AtomicU64);

impl Clone for StoreRevisionState {
    fn clone(&self) -> Self {
        Self(AtomicU64::new(self.0.load(Ordering::Relaxed)))
    }
}

impl StoreRevisionState {
    pub(crate) fn invalidate(&mut self) {
        *self.0.get_mut() = 0;
    }

    pub(crate) fn current(&self) -> StoreRevision {
        static NEXT: AtomicU64 = AtomicU64::new(1);

        let current = self.0.load(Ordering::Relaxed);
        if current != 0 {
            return StoreRevision(current);
        }
        let next = NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |old| {
                old.checked_add(1)
            })
            .expect("store revision space exhausted");
        match self
            .0
            .compare_exchange(0, next, Ordering::Relaxed, Ordering::Relaxed)
        {
            Ok(_) => StoreRevision(next),
            Err(current) => StoreRevision(current),
        }
    }
}

/// Record touched IDs while an exclusive publisher owns the world.
#[derive(Clone, Debug)]
pub(crate) struct MutationLog<I>(Option<Vec<I>>);

impl<I> Default for MutationLog<I> {
    fn default() -> Self {
        Self(None)
    }
}

impl<I> MutationLog<I> {
    pub(crate) fn record(&mut self, id: I) {
        if let Some(ids) = &mut self.0 {
            ids.push(id);
        }
    }

    /// An untracked store has no previous authoritative sample.
    pub(crate) fn take(&mut self) -> Option<Vec<I>> {
        self.0.replace(Vec::new())
    }
}

/// Keep written IDs until each registered reader consumes them.
#[derive(Clone, Debug)]
struct MutationReaders {
    primary: Option<usize>,
    additional: [Option<usize>; 2],
}

impl MutationReaders {
    fn compact<I>(&mut self, ids: &mut Vec<I>) {
        let len = ids.len();
        let consumed = self
            .primary
            .unwrap_or(len)
            .min(self.additional[0].unwrap_or(len))
            .min(self.additional[1].unwrap_or(len));
        if consumed != 0 {
            if consumed == len {
                ids.clear();
            } else {
                ids.drain(..consumed);
            }
            self.primary = self.primary.map(|offset| offset - consumed);
            for offset in self.additional.iter_mut().flatten() {
                *offset -= consumed;
            }
        }
    }
}

/// Stable monotonic IDs, with tombstones retained across serialization.
#[derive(Clone, Debug, Serialize)]
pub struct Store<I, T> {
    slots: Vec<Option<T>>,
    #[serde(skip)]
    live: usize,
    #[serde(skip)]
    marker: PhantomData<I>,
    #[serde(skip)]
    revision: StoreRevisionState,
    #[serde(skip)]
    mutations: MutationLog<I>,
    #[serde(skip)]
    mutation_readers: Option<Box<MutationReaders>>,
}
impl<I, T> Default for Store<I, T> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            live: 0,
            marker: PhantomData,
            revision: StoreRevisionState::default(),
            mutations: MutationLog::default(),
            mutation_readers: None,
        }
    }
}

impl<'de, I, T: Deserialize<'de>> Deserialize<'de> for Store<I, T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename = "Store")]
        struct Saved<T> {
            slots: Vec<Option<T>>,
        }

        let Saved { slots } = Saved::deserialize(deserializer)?;
        let live = slots.iter().filter(|slot| slot.is_some()).count();
        Ok(Self {
            slots,
            live,
            marker: PhantomData,
            revision: StoreRevisionState::default(),
            mutations: MutationLog::default(),
            mutation_readers: None,
        })
    }
}

impl<I: Id, T> Store<I, T> {
    pub fn new() -> Self {
        Self::default()
    }
    pub(crate) fn slots(&self) -> impl ExactSizeIterator<Item = Option<&T>> {
        self.slots.iter().map(Option::as_ref)
    }
    pub fn insert(&mut self, value: T) -> I {
        let id = I::from_index(self.slots.len());
        self.slots.push(Some(value));
        self.live += 1;
        self.revision.invalidate();
        self.mutations.record(id);
        id
    }
    /// Allocate an ID for a record kept outside these slots.
    pub(crate) fn reserve(&mut self) -> I {
        let id = I::from_index(self.slots.len());
        self.slots.push(None);
        id
    }

    /// Place a registered record into its previously reserved slot.
    pub(crate) fn fill_reserved(&mut self, id: I, value: T) {
        let slot = &mut self.slots[id.index()];
        assert!(slot.is_none(), "reserved slot is already filled");
        *slot = Some(value);
        self.live += 1;
        self.revision.invalidate();
        self.mutations.record(id);
    }

    pub fn get(&self, id: I) -> Option<&T> {
        self.slots.get(id.index())?.as_ref()
    }
    pub fn get_mut(&mut self, id: I) -> Option<&mut T> {
        let value = self.slots.get_mut(id.index())?.as_mut()?;
        self.revision.invalidate();
        self.mutations.record(id);
        Some(value)
    }
    pub fn remove(&mut self, id: I) -> Option<T> {
        let value = self.slots.get_mut(id.index())?.take()?;
        self.live -= 1;
        self.revision.invalidate();
        self.mutations.record(id);
        Some(value)
    }
    pub fn contains(&self, id: I) -> bool {
        self.get(id).is_some()
    }
    pub(crate) fn is_tombstone(&self, id: I) -> bool {
        self.slots.get(id.index()).is_some_and(Option::is_none)
    }
    pub fn iter(&self) -> impl Iterator<Item = (I, &T)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, v)| v.as_ref().map(|v| (I::from_index(i), v)))
    }
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (I, &mut T)> {
        self.revision.invalidate();
        self.slots
            .iter_mut()
            .enumerate()
            .filter_map(|(i, v)| v.as_mut().map(|v| (I::from_index(i), v)))
            .inspect(|&(id, _)| self.mutations.record(id))
    }

    pub(crate) fn take_changes(&mut self) -> Option<Vec<I>> {
        let Some(readers) = &mut self.mutation_readers else {
            return self.mutations.take();
        };
        let ids = self.mutations.0.as_mut().unwrap();
        let changes = readers.primary.replace(ids.len()).map(|start| {
            if start == 0
                && readers
                    .additional
                    .iter()
                    .flatten()
                    .all(|&offset| offset == ids.len())
            {
                readers.primary = Some(0);
                for offset in readers.additional.iter_mut().flatten() {
                    *offset = 0;
                }
                std::mem::take(ids)
            } else {
                ids[start..].to_vec()
            }
        });
        readers.compact(ids);
        changes
    }

    /// Read the same writes independently from `take_changes`. The first call
    /// starts tracking and asks the caller to establish its baseline.
    pub(crate) fn take_secondary_changes(&mut self) -> Option<Vec<I>> {
        self.read_additional_changes(0, <[I]>::to_vec)
    }

    pub(crate) fn stop_secondary_changes(&mut self) {
        self.stop_additional_changes(0);
    }

    /// Read building changes into a reusable buffer. `false` asks for a fresh sample.
    pub(crate) fn copy_building_changes(&mut self, changes: &mut Vec<I>) -> bool {
        changes.clear();
        self.read_additional_changes(1, |ids| changes.extend_from_slice(ids))
            .is_some()
    }

    pub(crate) fn stop_building_changes(&mut self) {
        self.stop_additional_changes(1);
    }

    fn read_additional_changes<R>(
        &mut self,
        reader: usize,
        read: impl FnOnce(&[I]) -> R,
    ) -> Option<R> {
        let primary = self.mutations.0.as_ref().map(|_| 0);
        let readers = self.mutation_readers.get_or_insert_with(|| {
            Box::new(MutationReaders {
                primary,
                additional: [None; 2],
            })
        });
        let ids = self.mutations.0.get_or_insert_with(Vec::new);
        let start = readers.additional[reader].replace(ids.len())?;
        let changes = read(&ids[start..]);
        if start != ids.len() {
            readers.compact(ids);
        }
        Some(changes)
    }

    fn stop_additional_changes(&mut self, reader: usize) {
        let Some(readers) = &mut self.mutation_readers else {
            return;
        };
        if readers.additional[reader].take().is_none() {
            return;
        }
        if readers.additional.iter().flatten().next().is_some() {
            readers.compact(self.mutations.0.as_mut().unwrap());
        } else {
            if let Some(start) = readers.primary {
                self.mutations.0.as_mut().unwrap().drain(..start);
            } else {
                self.mutations.0 = None;
            }
            self.mutation_readers = None;
        }
    }
    pub fn ids(&self) -> impl Iterator<Item = I> + '_ {
        self.iter().map(|(id, _)| id)
    }
    pub fn len(&self) -> usize {
        self.live
    }
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    /// Identify the live contents for a derived index. Only stores used as an
    /// index dependency allocate an identity. Clones keep it until a mutation.
    pub(crate) fn revision(&self) -> StoreRevision {
        self.revision.current()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::UnitId;
    #[test]
    fn tombstones_survive_roundtrip() {
        let mut s = Store::<UnitId, u32>::new();
        assert!(s.is_empty());
        let a = s.insert(1);
        let b = s.insert(2);
        assert_eq!(s.len(), 2);
        assert_eq!(s.remove(a), Some(1));
        assert_eq!(s.remove(a), None);
        assert_eq!(s.remove(UnitId(90)), None);
        assert_eq!(s.len(), 1);
        let saved = serde_json::to_string(&s).unwrap();
        assert_eq!(saved, r#"{"slots":[null,2]}"#);
        let mut s: Store<UnitId, u32> = serde_json::from_str(&saved).unwrap();
        assert_eq!(s.len(), 1);
        assert!(!s.is_empty());
        assert_eq!(s.insert(3), UnitId(2));
        assert_eq!(s.len(), 2);
        assert_eq!(s.ids().collect::<Vec<_>>(), vec![b, UnitId(2)]);
        assert_eq!(s.remove(b), Some(2));
        assert_eq!(s.remove(UnitId(2)), Some(3));
        assert!(s.is_empty());
    }

    #[test]
    fn mutation_readers_preserve_each_others_pending_changes() {
        let mut store = Store::<UnitId, u32>::new();
        assert_eq!(store.take_secondary_changes(), None);
        let first = store.insert(1);
        assert_eq!(store.take_changes(), None);
        let second = store.insert(2);
        assert_eq!(store.take_changes(), Some(vec![second]));
        assert_eq!(store.take_secondary_changes(), Some(vec![first, second]));

        store.get_mut(first);
        assert_eq!(store.take_secondary_changes(), Some(vec![first]));
        store.remove(second);
        assert_eq!(store.take_secondary_changes(), Some(vec![second]));
        assert_eq!(store.take_changes(), Some(vec![first, second]));

        store.get_mut(first);
        assert_eq!(store.take_changes(), Some(vec![first]));
        store.get_mut(first);
        store.stop_secondary_changes();
        assert_eq!(store.take_changes(), Some(vec![first]));
        assert_eq!(store.take_secondary_changes(), None);
    }

    #[test]
    fn building_mutation_reader_is_independent_of_religion_and_visibility() {
        let mut store = Store::<UnitId, u32>::new();
        let mut changes = Vec::new();
        assert!(!store.copy_building_changes(&mut changes));
        let first = store.insert(1);
        assert_eq!(store.take_secondary_changes(), None);
        let second = store.insert(2);
        assert_eq!(store.take_changes(), None);
        assert!(store.copy_building_changes(&mut changes));
        assert_eq!(changes, [first, second]);
        store.remove(first);
        store.stop_building_changes();
        assert_eq!(store.take_secondary_changes(), Some(vec![second, first]));
        assert_eq!(store.take_changes(), Some(vec![first]));

        assert!(!store.copy_building_changes(&mut changes));
        assert!(changes.is_empty());
        store.get_mut(second);
        store.stop_secondary_changes();
        assert_eq!(store.take_changes(), Some(vec![second]));
        assert!(store.copy_building_changes(&mut changes));
        assert_eq!(changes, [second]);
        assert_eq!(store.take_secondary_changes(), None);
    }
}
