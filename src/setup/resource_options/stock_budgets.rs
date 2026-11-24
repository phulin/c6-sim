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
    StockResource("citrus", 2),
    StockResource("cocoa", 2),
    StockResource("coffee", 2),
    StockResource("cotton", 2),
    StockResource("diamonds", 2),
    StockResource("dyes", 2),
    StockResource("furs", 2),
    StockResource("gypsum", 2),
    StockResource("incense", 2),
    StockResource("ivory", 2),
    StockResource("jade", 2),
    StockResource("marble", 2),
    StockResource("mercury", 2),
    StockResource("salt", 2),
    StockResource("silk", 2),
    StockResource("silver", 2),
    StockResource("spices", 2),
    StockResource("sugar", 2),
    StockResource("tea", 2),
    StockResource("tobacco", 2),
    StockResource("truffles", 2),
    StockResource("wine", 2),
    StockResource("amber", 2),
    StockResource("olives", 2),
];
const SEA_LUXURIES: &[StockResource] = &[
    StockResource("pearls", 1),
    StockResource("whales", 1),
    StockResource("amber", 1),
    StockResource("turtles", 5),
];
const LAND_STRATEGICS: &[StockResource] = &[
    StockResource("aluminum", 7),
    StockResource("coal", 10),
    StockResource("horses", 11),
    StockResource("iron", 10),
    StockResource("niter", 10),
    StockResource("oil", 10),
    StockResource("uranium", 5),
];
const SEA_STRATEGICS: &[StockResource] = &[StockResource("oil", 8)];
const LAND_BONUSES: &[StockResource] = &[
    StockResource("bananas", 4),
    StockResource("cattle", 6),
    StockResource("copper", 4),
    StockResource("deer", 4),
    StockResource("rice", 6),
    StockResource("sheep", 4),
    StockResource("stone", 10),
    StockResource("wheat", 10),
];
const SEA_BONUSES: &[StockResource] = &[StockResource("crabs", 17), StockResource("fish", 23)];

#[derive(Clone, Copy)]
pub(in crate::setup) struct StockResource(&'static str, u32);

impl StockResource {
    pub(in crate::setup) fn kind(self) -> ResourceKind {
        self.0.into()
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
    pub(in crate::setup) const ORDER: [Self; 6] = [
        Self::LandLuxury,
        Self::SeaLuxury,
        Self::LandStrategic,
        Self::SeaStrategic,
        Self::LandBonus,
        Self::SeaBonus,
    ];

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
    use crate::{geography::ContinentId, ids::PlotId, rules::Ruleset};

    fn budgets(profile: MapProfile, start: StartPosition) -> StockResourceBudgets {
        StockResourceBudgets::new(
            Resources::Standard,
            profile,
            start,
            &mut Rng::stock_gameplay(0),
        )
    }

    fn continent(plots: u32) -> ContinentStamp {
        ContinentStamp {
            id: ContinentId(1),
            name: "Asia",
            plots: (0..plots).map(PlotId).collect(),
        }
    }

    fn quotas(quotas: impl IntoIterator<Item = ResourceQuota>) -> Vec<(ResourceKind, usize)> {
        quotas
            .into_iter()
            .map(|quota| (quota.resource, quota.plots))
            .collect()
    }

    #[test]
    fn resolves_density_with_one_native_draw_only_for_random() {
        let mut rng = Rng::stock_gameplay(42);
        let before = rng.clone();
        for (setting, density) in [
            (Resources::Sparse, 0.27),
            (Resources::Standard, 0.30),
            (Resources::Abundant, 0.33),
        ] {
            let budgets = StockResourceBudgets::new(
                setting,
                MapProfile::Pangaea,
                StartPosition::Standard,
                &mut rng,
            );
            assert_eq!(budgets.density, density);
            assert_eq!(rng, before);
        }

        let mut expected = before;
        let mut seen = [false; 9];
        for _ in 0..100 {
            let draw = expected.native_below(9);
            seen[draw as usize] = true;
            let budgets = StockResourceBudgets::new(
                Resources::Random,
                MapProfile::Pangaea,
                StartPosition::Standard,
                &mut rng,
            );
            assert_eq!(budgets.density, f64::from(26 + draw) / 100.0);
            let (luxury_factor, strategic_factor) = match draw {
                0..=3 => (4.0, 2.5),
                4 => (3.0, 3.0),
                _ => (1.5, 1.5),
            };
            assert_eq!(
                budgets.sea_adjacency_factor(SeaPlacementPass::Luxury),
                luxury_factor
            );
            assert_eq!(
                budgets.sea_adjacency_factor(SeaPlacementPass::Strategic),
                strategic_factor
            );
            assert_eq!(rng, expected);
        }
        assert!(seen.into_iter().all(|seen| seen));
    }

    #[test]
    fn pass_order_and_catalog_sizes_are_stock() {
        use ResourcePass::*;
        assert_eq!(
            ResourcePass::ORDER,
            [
                LandLuxury,
                SeaLuxury,
                LandStrategic,
                SeaStrategic,
                LandBonus,
                SeaBonus
            ]
        );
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
                assert_eq!(rules.resources[resource.as_str()].class, class);
            }
        }
    }

    #[test]
    fn luxury_assignments_deplete_catalog_even_for_small_continents() {
        let ordinary = budgets(MapProfile::Pangaea, StartPosition::Standard);
        let catalog = ResourcePass::LandLuxury.catalog();
        let mut shuffled_tail = catalog[19..].iter().rev().copied();
        assert_eq!(
            quotas(ordinary.land_luxury(&continent(1), &mut shuffled_tail)),
            [
                ("olives".into(), 1),
                ("amber".into(), 1),
                ("wine".into(), 1),
                ("truffles".into(), 1)
            ]
        );
        assert_eq!(
            quotas(ordinary.land_luxury(&continent(1000), &mut shuffled_tail)),
            [("tobacco".into(), 14)]
        );
        assert!(
            ordinary
                .land_luxury(&continent(1000), &mut shuffled_tail)
                .is_empty()
        );

        let one_type = |start| {
            budgets(MapProfile::InlandSea, start)
                .land_luxury(&continent(1000), &mut catalog[..1].iter().copied())
                .remove(0)
                .plots
        };
        assert_eq!(one_type(StartPosition::Standard), 7);
        assert_eq!(one_type(StartPosition::Balanced), 7);
        assert_eq!(one_type(StartPosition::Legendary), 14);
    }

    #[test]
    fn strategic_weight_rows_depend_on_start_position_and_continent_count() {
        for start in [StartPosition::Standard, StartPosition::Legendary] {
            let ordinary = budgets(MapProfile::Continents, start);
            for count in 1..=8 {
                assert_eq!(ordinary.land_strategic_weights(count), [1.0; 7]);
            }
            for count in [0, 9] {
                assert!(ordinary.land_strategic_weights(count).is_empty());
            }
        }
        let balanced = budgets(MapProfile::Continents, StartPosition::Balanced);
        for count in 0..=9 {
            assert_eq!(balanced.land_strategic_weights(count), vec![1.0; count]);
        }
    }

    #[test]
    fn strategic_weights_keep_the_minimum_on_the_eighth_continent() {
        let standard = budgets(MapProfile::Continents, StartPosition::Standard);
        let balanced = budgets(MapProfile::Continents, StartPosition::Balanced);
        let tiny = continent(1);
        let large = continent(1000);
        let ordinary_weights = standard.land_strategic_weights(8);
        let balanced_weights = balanced.land_strategic_weights(8);
        let ordinary_eighth = ordinary_weights.get(7).copied().unwrap_or_default();
        let catalog = || LAND_STRATEGICS.iter().copied();
        let ordinary_seventh = || standard.land_strategic(&large, ordinary_weights[6], catalog());
        assert_eq!(
            quotas(ordinary_seventh()),
            [
                ("aluminum".into(), 7),
                ("coal".into(), 10),
                ("horses".into(), 11),
                ("iron".into(), 10),
                ("niter".into(), 10),
                ("oil".into(), 10),
                ("uranium".into(), 5),
            ]
        );
        assert!(
            standard
                .land_strategic(&large, ordinary_eighth, catalog())
                .all(|quota| quota.plots == 1)
        );
        assert!(
            standard
                .land_strategic(&tiny, ordinary_weights[0], catalog())
                .all(|quota| quota.plots == 1)
        );
        assert_eq!(
            quotas(balanced.land_strategic(&large, balanced_weights[7], catalog())),
            quotas(ordinary_seventh())
        );
    }

    #[test]
    fn sea_slots_and_occurrences_depend_on_profile_and_size() {
        use MapSize::*;
        use SeaPlacementPass::{Luxury, Strategic};
        for (profile, expected) in [
            (MapProfile::Pangaea, [1, 1, 1, 2, 2, 2]),
            (MapProfile::Continents, [1, 2, 2, 2, 3, 3]),
        ] {
            for (size, luxury) in [Duel, Tiny, Small, Standard, Large, Huge]
                .into_iter()
                .zip(expected)
            {
                assert_eq!(
                    SeaResourceSlots::for_map(profile, size),
                    Some(SeaResourceSlots {
                        luxury,
                        strategic: 1
                    })
                );
            }
        }

        let continents = budgets(MapProfile::Continents, StartPosition::Standard);
        let duel = SeaResourceSlots::for_map(MapProfile::Continents, Duel).unwrap();
        let huge = SeaResourceSlots::for_map(MapProfile::Continents, Huge).unwrap();
        for (pass, slots, occurrence) in [
            (Luxury, duel, 5.799),
            (Luxury, huge, 2.8995),
            (Strategic, huge, 1.085),
        ] {
            let observed = continents.sea_occurrence(pass, 200, slots).unwrap();
            assert!((observed - occurrence).abs() < 1e-12);
            assert_eq!(continents.sea_occurrence(pass, 0, slots), Some(0.0));
        }
        assert_eq!(Luxury.frequency_multiplier(SEA_LUXURIES[3]), 5.0);
        assert_eq!(Strategic.frequency_multiplier(SEA_STRATEGICS[0]), 1.0);

        let inland = budgets(MapProfile::InlandSea, StartPosition::Standard);
        for size in [Duel, Tiny, Small, Standard, Large, Huge] {
            let slots = SeaResourceSlots::for_map(MapProfile::InlandSea, size).unwrap();
            assert_eq!(
                slots,
                SeaResourceSlots {
                    luxury: 0,
                    strategic: 0
                }
            );
            assert_eq!(inland.sea_occurrence(Luxury, 200, slots), None);
            assert_eq!(inland.sea_occurrence(Strategic, 200, slots), None);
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

    #[test]
    fn bonus_caps_use_each_pass_eligible_count_and_the_sea_multiplier() {
        let ordinary = budgets(MapProfile::Pangaea, StartPosition::Standard);
        let inland = budgets(MapProfile::InlandSea, StartPosition::Standard);
        assert_eq!(
            quotas(ordinary.land_bonus(576)),
            [
                ("bananas".into(), 8),
                ("cattle".into(), 12),
                ("copper".into(), 8),
                ("deer".into(), 8),
                ("rice".into(), 12),
                ("sheep".into(), 8),
                ("stone".into(), 21),
                ("wheat".into(), 21),
            ]
        );
        assert_eq!(
            quotas(ordinary.sea_bonus(400)),
            [("crabs".into(), 37), ("fish".into(), 50)]
        );
        assert_eq!(
            quotas(inland.sea_bonus(400)),
            [("crabs".into(), 30), ("fish".into(), 40)]
        );
        assert!(ordinary.land_bonus(1).all(|quota| quota.plots == 0));
        assert!(ordinary.sea_bonus(0).all(|quota| quota.plots == 0));
    }
}
