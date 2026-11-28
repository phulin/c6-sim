use crate::ids::Id;
use serde::{Deserialize, Deserializer, Serialize};
use std::marker::PhantomData;

/// Stable monotonic IDs, with tombstones retained across serialization.
#[derive(Clone, Debug, Serialize)]
pub struct Store<I, T> {
    slots: Vec<Option<T>>,
    #[serde(skip)]
    live: usize,
    #[serde(skip)]
    marker: PhantomData<I>,
}
impl<I, T> Default for Store<I, T> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            live: 0,
            marker: PhantomData,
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
    }

    pub fn get(&self, id: I) -> Option<&T> {
        self.slots.get(id.index())?.as_ref()
    }
    pub fn get_mut(&mut self, id: I) -> Option<&mut T> {
        self.slots.get_mut(id.index())?.as_mut()
    }
    pub fn remove(&mut self, id: I) -> Option<T> {
        let value = self.slots.get_mut(id.index())?.take()?;
        self.live -= 1;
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
        self.slots
            .iter_mut()
            .enumerate()
            .filter_map(|(i, v)| v.as_mut().map(|v| (I::from_index(i), v)))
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
}
