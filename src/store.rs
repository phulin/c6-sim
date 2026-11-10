use crate::ids::Id;
use serde::{Deserialize, Serialize};
use std::marker::PhantomData;

/// Stable monotonic IDs, with tombstones retained across serialization.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Store<I, T> {
    slots: Vec<Option<T>>,
    #[serde(skip)]
    marker: PhantomData<I>,
}
impl<I, T> Default for Store<I, T> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            marker: PhantomData,
        }
    }
}
impl<I: Id, T> Store<I, T> {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn insert(&mut self, value: T) -> I {
        let id = I::from_index(self.slots.len());
        self.slots.push(Some(value));
        id
    }
    pub fn get(&self, id: I) -> Option<&T> {
        self.slots.get(id.index())?.as_ref()
    }
    pub fn get_mut(&mut self, id: I) -> Option<&mut T> {
        self.slots.get_mut(id.index())?.as_mut()
    }
    pub fn remove(&mut self, id: I) -> Option<T> {
        self.slots.get_mut(id.index())?.take()
    }
    pub fn contains(&self, id: I) -> bool {
        self.get(id).is_some()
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
        self.iter().count()
    }
    pub fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::UnitId;
    #[test]
    fn tombstones_survive_roundtrip() {
        let mut s = Store::<UnitId, u32>::new();
        let a = s.insert(1);
        let b = s.insert(2);
        assert_eq!(s.remove(a), Some(1));
        let mut s: Store<UnitId, u32> =
            serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(s.insert(3), UnitId(2));
        assert_eq!(s.ids().collect::<Vec<_>>(), vec![b, UnitId(2)]);
        assert_eq!(s.get(UnitId(90)), None);
    }
}
