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
    PlotId
);
