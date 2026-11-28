//! Feature clearing and related yields. See `docs/city-economy.md#workers-features-and-resources`.
use crate::model::{Feature, Plot};
use crate::research::membership::TechnologyId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Removal {
    pub technology: TechnologyId,
    pub food: i32,
    pub production: i32,
}

pub(crate) const DEFINITIONS: [(Feature, Removal); 3] = [
    (
        Feature::Woods,
        Removal {
            technology: TechnologyId::Mining,
            food: 0,
            production: 2000,
        },
    ),
    (
        Feature::Rainforest,
        Removal {
            technology: TechnologyId::BronzeWorking,
            food: 1000,
            production: 1000,
        },
    ),
    (
        Feature::Marsh,
        Removal {
            technology: TechnologyId::Irrigation,
            food: 2000,
            production: 0,
        },
    ),
];

pub(crate) fn definition(feature: Feature) -> Option<Removal> {
    DEFINITIONS
        .into_iter()
        .find_map(|(kind, removal)| (feature == kind).then_some(removal))
}

pub(crate) fn assess_plot(
    tile: &Plot,
    researched: impl FnOnce(Feature, Removal) -> bool,
) -> Result<Removal, &'static str> {
    let feature = tile.feature.ok_or("feature removal unsupported")?;
    let mut removal = definition(feature).ok_or("feature removal unsupported")?;
    if !researched(feature, removal) {
        return Err("feature removal technology missing");
    }
    if feature == Feature::Woods && !crate::vegetation::old_growth(tile) {
        removal.food = 0;
        removal.production = 0;
    }
    Ok(removal)
}
