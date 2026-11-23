use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

pub trait Id: Copy + Eq + Ord + std::fmt::Debug {
    fn from_index(index: usize) -> Self;
    fn index(self) -> usize;
}
macro_rules! ids {
    ($($name:ident),* $(,)?) => {$ (
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub u32);
        impl Id for $name {
            fn from_index(index: usize) -> Self { Self(u32::try_from(index).expect("entity ID space exhausted")) }
            fn index(self) -> usize { self.0 as usize }
        }
    )* };
}
ids!(
    PlayerId,
    CityId,
    UnitId,
    TradeRouteId,
    ReligionId,
    DistrictId,
    PlotId,
    RiverId
);

/// Merge two sorted, unique sequences, yielding each value once.
pub(crate) fn merge_names<'a, T: Ord + ?Sized + 'a>(
    left: impl Iterator<Item = &'a T>,
    right: impl Iterator<Item = &'a T>,
) -> impl Iterator<Item = &'a T> {
    let mut left = left.peekable();
    let mut right = right.peekable();
    std::iter::from_fn(move || match (left.peek(), right.peek()) {
        (Some(a), Some(b)) => match a.cmp(b) {
            Ordering::Less => left.next(),
            Ordering::Greater => right.next(),
            Ordering::Equal => {
                right.next();
                left.next()
            }
        },
        (Some(_), None) => left.next(),
        (None, _) => right.next(),
    })
}
