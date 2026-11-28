use super::Resources;
use crate::{
    geography::ContinentStamp,
    model::{MapSize, ResourceKind},
    rng::Rng,
    setup::{MapProfile, StartPosition},
};

const LUXURY_SHARE: f64 = 19.33 / 100.0;
const STRATEGIC_SHARE: f64 = 21.7 / 100.0;
const BONUS_SHARE: f64 = (100.0 - 21.7 - 19.33) / 100.0;
const LAND_LUXURY_TYPE_SLOTS: usize = 4;

// Entries follow the stock resource catalog order within each pass, before shuffling.
const LAND_LUXURIES: &[StockResource] = &[
    StockResource(ResourceKind::Citrus, 2),
    StockResource(ResourceKind::Cocoa, 2),
    StockResource(ResourceKind::Coffee, 2),
    StockResource(ResourceKind::Cotton, 2),
    StockResource(ResourceKind::Diamonds, 2),
    StockResource(ResourceKind::Dyes, 2),
    StockResource(ResourceKind::Furs, 2),
    StockResource(ResourceKind::Gypsum, 2),
    StockResource(ResourceKind::Incense, 2),
    StockResource(ResourceKind::Ivory, 2),
    StockResource(ResourceKind::Jade, 2),
    StockResource(ResourceKind::Marble, 2),
    StockResource(ResourceKind::Mercury, 2),
    StockResource(ResourceKind::Salt, 2),
    StockResource(ResourceKind::Silk, 2),
    StockResource(ResourceKind::Silver, 2),
    StockResource(ResourceKind::Spices, 2),
    StockResource(ResourceKind::Sugar, 2),
    StockResource(ResourceKind::Tea, 2),
    StockResource(ResourceKind::Tobacco, 2),
    StockResource(ResourceKind::Truffles, 2),
    StockResource(ResourceKind::Wine, 2),
    StockResource(ResourceKind::Amber, 2),
    StockResource(ResourceKind::Olives, 2),
];
const SEA_LUXURIES: &[StockResource] = &[
    StockResource(ResourceKind::Pearls, 1),
    StockResource(ResourceKind::Whales, 1),
    StockResource(ResourceKind::Amber, 1),
    StockResource(ResourceKind::Turtles, 5),
];
const LAND_STRATEGICS: &[StockResource] = &[
    StockResource(ResourceKind::Aluminum, 7),
    StockResource(ResourceKind::Coal, 10),
    StockResource(ResourceKind::Horses, 11),
    StockResource(ResourceKind::Iron, 10),
    StockResource(ResourceKind::Niter, 10),
    StockResource(ResourceKind::Oil, 10),
    StockResource(ResourceKind::Uranium, 5),
];
const SEA_STRATEGICS: &[StockResource] = &[StockResource(ResourceKind::Oil, 8)];
const LAND_BONUSES: &[StockResource] = &[
    StockResource(ResourceKind::Bananas, 4),
    StockResource(ResourceKind::Cattle, 6),
    StockResource(ResourceKind::Copper, 4),
    StockResource(ResourceKind::Deer, 4),
    StockResource(ResourceKind::Rice, 6),
    StockResource(ResourceKind::Sheep, 4),
    StockResource(ResourceKind::Stone, 10),
    StockResource(ResourceKind::Wheat, 10),
];
const SEA_BONUSES: &[StockResource] = &[
    StockResource(ResourceKind::Crabs, 17),
    StockResource(ResourceKind::Fish, 23),
];

#[derive(Clone, Copy)]
pub(in crate::setup) struct StockResource(ResourceKind, u32);

impl StockResource {
    pub(in crate::setup) fn kind(self) -> ResourceKind {
        self.0
    }

    pub(in crate::setup) fn frequency(self) -> f64 {
        f64::from(self.1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::setup) enum ResourcePass {
    LandLuxury,
    SeaLuxury,
    LandStrategic,
    SeaStrategic,
    LandBonus,
    SeaBonus,
}

impl ResourcePass {
    pub(in crate::setup) fn catalog(self) -> &'static [StockResource] {
        match self {
            Self::LandLuxury => LAND_LUXURIES,
            Self::SeaLuxury => SEA_LUXURIES,
            Self::LandStrategic => LAND_STRATEGICS,
            Self::SeaStrategic => SEA_STRATEGICS,
            Self::LandBonus => LAND_BONUSES,
            Self::SeaBonus => SEA_BONUSES,
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::setup) enum SeaPlacementPass {
    Luxury,
    Strategic,
}

impl SeaPlacementPass {
    pub(in crate::setup) fn catalog(self) -> &'static [StockResource] {
        match self {
            Self::Luxury => ResourcePass::SeaLuxury.catalog(),
            Self::Strategic => ResourcePass::SeaStrategic.catalog(),
        }
    }

    pub(in crate::setup) fn slots(self, slots: SeaResourceSlots) -> usize {
        match self {
            Self::Luxury => slots.luxury,
            Self::Strategic => slots.strategic,
        }
    }

    pub(in crate::setup) fn frequency_multiplier(self, resource: StockResource) -> f64 {
        match self {
            Self::Luxury => resource.frequency(),
            Self::Strategic => 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::setup) enum SeaResourceBand {
    Polarward,
    Equatorial,
}

impl SeaResourceBand {
    pub(in crate::setup) const ORDER: [Self; 2] = [Self::Polarward, Self::Equatorial];

    pub(in crate::setup) fn contains_row(self, row: u32, height: u32) -> bool {
        let half_height = f64::from(height) / 2.0;
        let latitude = (f64::from(row) - half_height).abs() / half_height * 100.0;
        match self {
            Self::Polarward => latitude > 35.1 && latitude < 100.0,
            Self::Equatorial => latitude > 0.0 && latitude < 35.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::setup) struct SeaResourceSlots {
    pub luxury: usize,
    pub strategic: usize,
}

impl SeaResourceSlots {
    pub(in crate::setup) fn for_map(profile: MapProfile, size: MapSize) -> Option<Self> {
        use MapSize::*;
        let luxury = match (profile, size) {
            (MapProfile::InlandSea, _) => {
                return Some(Self {
                    luxury: 0,
                    strategic: 0,
                });
            }
            (MapProfile::Pangaea, Duel | Tiny | Small) | (MapProfile::Continents, Duel) => 1,
            (MapProfile::Pangaea, Standard | Large | Huge)
            | (MapProfile::Continents, Tiny | Small | Standard) => 2,
            (MapProfile::Continents, Large | Huge) => 3,
            _ => return None,
        };
        Some(Self {
            luxury,
            strategic: 1,
        })
    }

    pub(in crate::setup) fn per_band(slots: usize) -> usize {
        slots.div_ceil(2)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::setup) struct ResourceQuota {
    pub resource: ResourceKind,
    pub plots: usize,
}

impl ResourceQuota {
    fn new(resource: StockResource, plots: usize) -> Self {
        Self {
            resource: resource.kind(),
            plots,
        }
    }
}

pub(in crate::setup) struct StockResourceBudgets {
    density: f64,
    profile: MapProfile,
    start: StartPosition,
}

impl StockResourceBudgets {
    pub(in crate::setup) fn new(
        setting: Resources,
        profile: MapProfile,
        start: StartPosition,
        map_rng: &mut Rng,
    ) -> Self {
        let percent = match setting {
            Resources::Sparse => 27,
            Resources::Standard => 30,
            Resources::Abundant => 33,
            Resources::Random => 26 + map_rng.native_below(9),
        };
        Self {
            density: f64::from(percent) / 100.0,
            profile,
            start,
        }
    }

    /// Each continent takes up to four entries from the shared shuffled catalog.
    /// Entries are consumed even if their quota cannot be placed.
    pub(in crate::setup) fn land_luxury(
        &self,
        continent: &ContinentStamp,
        shuffled_luxuries: &mut impl Iterator<Item = StockResource>,
    ) -> Vec<ResourceQuota> {
        // Include all stamped plots, including inland lakes.
        let mut area = continent.plots.len() as f64;
        if self.profile == MapProfile::InlandSea && self.start != StartPosition::Legendary {
            area /= 2.0;
        }
        let per_type =
            (self.density * area * LUXURY_SHARE / LAND_LUXURY_TYPE_SLOTS as f64).max(1.0) as usize;
        shuffled_luxuries
            .take(LAND_LUXURY_TYPE_SLOTS)
            .map(|resource| ResourceQuota::new(resource, per_type))
            .collect()
    }

    pub(in crate::setup) fn land_strategic_weights(&self, continent_count: usize) -> Vec<f64> {
        let slots = match (self.start, continent_count) {
            (StartPosition::Balanced, count) => count,
            (_, 1..=8) => 7,
            _ => 0,
        };
        vec![1.0; slots]
    }

    pub(in crate::setup) fn land_strategic(
        &self,
        continent: &ContinentStamp,
        weight: f64,
        catalog: impl Iterator<Item = StockResource>,
    ) -> impl Iterator<Item = ResourceQuota> {
        let total = total_frequency(LAND_STRATEGICS);
        let base = continent.plots.len() as f64 * self.density * STRATEGIC_SHARE;
        catalog.map(move |resource| {
            let quota = base * (resource.frequency() / total) * weight;
            let quota = if resource.1 > 1 {
                quota.max(1.0)
            } else {
                quota
            };
            ResourceQuota::new(resource, quota as usize)
        })
    }

    /// `coast_plots` counts all Coast globally except plots adjacent to Ice.
    pub(in crate::setup) fn sea_occurrence(
        &self,
        pass: SeaPlacementPass,
        coast_plots: usize,
        slots: SeaResourceSlots,
    ) -> Option<f64> {
        let per_band = SeaResourceSlots::per_band(pass.slots(slots));
        let (share, divisor) = match pass {
            SeaPlacementPass::Luxury => (LUXURY_SHARE, 2.0),
            SeaPlacementPass::Strategic => (STRATEGIC_SHARE, 12.0),
        };
        (per_band != 0)
            .then(|| self.density * coast_plots as f64 * share / per_band as f64 / divisor)
    }

    pub(in crate::setup) fn sea_adjacency_factor(&self, pass: SeaPlacementPass) -> f64 {
        if self.density > 0.30 {
            1.5
        } else if self.density == 0.30 {
            3.0
        } else {
            match pass {
                SeaPlacementPass::Luxury => 4.0,
                SeaPlacementPass::Strategic => 2.5,
            }
        }
    }

    /// Count each currently vacant plot globally that accepts any land bonus type.
    pub(in crate::setup) fn land_bonus(
        &self,
        eligible_plots: usize,
    ) -> impl Iterator<Item = ResourceQuota> {
        self.bonus(eligible_plots, LAND_BONUSES, 1.0)
    }

    /// Count each currently vacant plot globally that accepts any sea bonus type.
    /// Eligible lake plots contribute to this sea count.
    pub(in crate::setup) fn sea_bonus(
        &self,
        eligible_plots: usize,
    ) -> impl Iterator<Item = ResourceQuota> {
        let multiplier = if self.profile == MapProfile::InlandSea {
            1.0
        } else {
            1.25
        };
        self.bonus(eligible_plots, SEA_BONUSES, multiplier)
    }

    fn bonus(
        &self,
        eligible_plots: usize,
        catalog: &'static [StockResource],
        multiplier: f64,
    ) -> impl Iterator<Item = ResourceQuota> {
        let base = self.density * eligible_plots as f64 * BONUS_SHARE / total_frequency(catalog);
        catalog.iter().copied().map(move |resource| {
            ResourceQuota::new(
                resource,
                (base * multiplier * resource.frequency()) as usize,
            )
        })
    }
}

fn total_frequency(catalog: &[StockResource]) -> f64 {
    catalog.iter().map(|resource| resource.frequency()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Ruleset;

    #[test]
    fn resource_catalog_sizes_are_stock() {
        use ResourcePass::*;
        let rules = Ruleset::stock();
        for (pass, count, total, class) in [
            (LandLuxury, 24, 48.0, crate::rules::ResourceClass::Luxury),
            (SeaLuxury, 4, 8.0, crate::rules::ResourceClass::Luxury),
            (
                LandStrategic,
                7,
                63.0,
                crate::rules::ResourceClass::Strategic,
            ),
            (SeaStrategic, 1, 8.0, crate::rules::ResourceClass::Strategic),
            (LandBonus, 8, 48.0, crate::rules::ResourceClass::Bonus),
            (SeaBonus, 2, 40.0, crate::rules::ResourceClass::Bonus),
        ] {
            let catalog = pass.catalog();
            assert_eq!(catalog.len(), count);
            assert_eq!(total_frequency(catalog), total);
            for resource in catalog.iter().map(|resource| resource.kind()) {
                assert_eq!(rules.resources[resource].class, class);
            }
        }
    }

    #[test]
    fn sea_bands_exclude_boundaries_and_the_exact_equator() {
        let [polarward, equatorial] = SeaResourceBand::ORDER;
        assert!(polarward.contains_row(1, 200));
        assert!(polarward.contains_row(199, 200));
        assert!(equatorial.contains_row(99, 200));

        for row in [0, 650, 649, 1000, 1350, 1351] {
            assert!(!polarward.contains_row(row, 2000));
            assert!(!equatorial.contains_row(row, 2000));
        }
    }
}
