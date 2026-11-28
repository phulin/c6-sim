use super::natural_wonders::{Ranked, rank};
use super::{ResourcePlacements, record_resource_placement};
use crate::{
    geography::{ContinentStamp, WonderId, WonderInstance, wonder_allows_generated_resource},
    hex::Board,
    ids::PlotId,
    model::{Feature, Plot, ResourceKind, Terrain},
    rng::Rng,
    setup::resource_options::stock_budgets::{ResourcePass, ResourceQuota, StockResourceBudgets},
};
use std::collections::{BTreeMap, BTreeSet};

/// Places Land Strategics after Sea Luxuries in ascending continent ID order.
pub(super) fn place(
    board: &mut Board,
    stamps: &[ContinentStamp],
    wonders: &BTreeMap<WonderId, WonderInstance>,
    starts: &BTreeSet<PlotId>,
    budgets: &StockResourceBudgets,
    rng: &mut Rng,
) -> ResourcePlacements {
    let mut continents: Vec<_> = stamps
        .iter()
        .filter(|stamp| !stamp.plots.is_empty())
        .collect();
    continents.sort_unstable_by_key(|stamp| stamp.id);
    let weights = shuffled(budgets.land_strategic_weights(continents.len()), rng);
    let mut catalog = ResourcePass::LandStrategic.catalog().to_vec();

    let mut placed = ResourcePlacements::default();
    for (index, continent) in continents.into_iter().enumerate() {
        let weight = weights.get(index).copied().unwrap_or_default();
        // The next continent shuffles this permutation. Ranking uses a separate copy.
        catalog = shuffled(catalog, rng);
        let quotas = rank_types(budgets.land_strategic(continent, weight, catalog.iter().copied()));
        let mut plots = continent.plots.clone();
        plots.sort_unstable();

        for quota in quotas {
            let candidates = rank_candidates(board, &plots, &quota.resource, wonders, starts, rng);
            for candidate in candidates.into_iter().take(quota.plots) {
                board.get_mut(candidate.value).unwrap().resource = Some(quota.resource.clone());
                record_resource_placement(&mut placed, candidate.value, &quota.resource);
            }
        }
    }
    placed
}

fn shuffled<T>(mut entries: Vec<T>, rng: &mut Rng) -> Vec<T> {
    (0..entries.len())
        .map(|_| {
            let index = rng.native_below(entries.len() as u16) as usize;
            entries.remove(index)
        })
        .collect()
}

fn rank_types(quotas: impl Iterator<Item = ResourceQuota>) -> Vec<ResourceQuota> {
    let mut entries: Vec<_> = quotas
        .map(|value| {
            // The stock sort looks up positions 1 through 7 against resource
            // IDs 40 through 46. All keys fall back to zero.
            Ranked { value, score: 0 }
        })
        .collect();
    rank(&mut entries);
    entries.into_iter().map(|entry| entry.value).collect()
}

fn rank_candidates(
    board: &Board,
    plots: &[PlotId],
    resource: &ResourceKind,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    starts: &BTreeSet<PlotId>,
    rng: &mut Rng,
) -> Vec<Ranked<PlotId>> {
    let mut neighbor_buffer = [PlotId(0); 6];
    let mut candidates = Vec::new();
    for &plot in plots {
        let tile = board.get(plot).unwrap();
        if tile.city.is_some()
            || tile.resource.is_some()
            || starts.contains(&plot)
            || !accepts(resource, tile)
            || !wonder_allows_generated_resource(wonders, board, plot)
        {
            continue;
        }

        let roll = rng.native_below(100);
        // At this generation stage every deposit carries one unit.
        let adjacent_quantity = board
            .neighbors_into(plot, &mut neighbor_buffer)
            .iter()
            .filter(|&&neighbor| board.get(neighbor).unwrap().resource.is_some())
            .count();
        // Multiply 500 / (15 * (1 + quantity)) + roll by three.
        let base = match adjacent_quantity {
            0 => 100,
            1 => 50,
            _ => continue,
        };
        candidates.push(Ranked {
            value: plot,
            score: base + 3 * roll,
        });
    }
    rank(&mut candidates);
    candidates
}

pub(super) fn accepts(kind: &ResourceKind, plot: &Plot) -> bool {
    use Feature::*;
    use Terrain::*;

    let resource = *kind;
    if let Some(feature) = plot.feature {
        return match feature {
            Woods => matches!(resource, ResourceKind::Coal | ResourceKind::Uranium),
            Rainforest => matches!(resource, ResourceKind::Aluminum | ResourceKind::Uranium),
            Marsh => resource == ResourceKind::Oil,
            Floodplains => match plot.terrain {
                Desert => resource == ResourceKind::Oil,
                Grassland | Plains => resource == ResourceKind::Niter,
                _ => false,
            },
            _ => false,
        };
    }

    let ground = (plot.terrain, plot.hills);
    match resource {
        ResourceKind::Aluminum => matches!(ground, (Desert, _) | (Plains, false)),
        ResourceKind::Coal => matches!(ground, (Grassland | Plains, true)),
        ResourceKind::Horses => matches!(ground, (Grassland | Plains, false)),
        ResourceKind::Iron => matches!(ground, (Desert | Grassland | Plains | Tundra, true)),
        ResourceKind::Niter => matches!(ground, (Desert | Grassland | Plains | Tundra, false)),
        ResourceKind::Oil => matches!(ground, (Coast | Desert | Snow | Tundra, false)),
        ResourceKind::Uranium => {
            matches!(plot.terrain, Desert | Grassland | Plains | Snow | Tundra)
        }
        _ => false,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{
        geography::ContinentId,
        model::MapSize,
        setup::{
            MapProfile, resource_options::stock_budgets::SeaResourceSlots,
        },
    };

    const WET_DUEL_QUOTAS: [(ResourceKind, usize); 7] = [
        (ResourceKind::Iron, 4),
        (ResourceKind::Horses, 5),
        (ResourceKind::Aluminum, 3),
        (ResourceKind::Oil, 4),
        (ResourceKind::Coal, 4),
        (ResourceKind::Niter, 4),
        (ResourceKind::Uranium, 2),
    ];

    pub(in crate::setup::map_profiles::stock_pangaea) struct WetDuelSeaStrategicEntry {
        pub board: Board,
        pub wonders: BTreeMap<WonderId, WonderInstance>,
        pub stamps: Vec<ContinentStamp>,
        pub budgets: StockResourceBudgets,
        pub rng: Rng,
        pub land_strategics: Vec<(PlotId, ResourceKind)>,
    }

    pub(in crate::setup::map_profiles::stock_pangaea) fn wet_duel_at_sea_strategic_entry()
    -> WetDuelSeaStrategicEntry {
        use super::super::sea_luxuries::{
            place as place_sea_luxuries,
            tests::{WetDuelSeaLuxuryEntry, wet_duel_at_sea_luxury_entry},
        };

        let WetDuelSeaLuxuryEntry {
            mut board,
            wonders,
            stamps,
            budgets,
            mut rng,
        } = wet_duel_at_sea_luxury_entry();
        let starts = BTreeSet::new();
        let slots = SeaResourceSlots::for_map(MapProfile::Pangaea, MapSize::Duel).unwrap();
        place_sea_luxuries(&mut board, &wonders, &starts, &budgets, slots, &mut rng);
        assert_eq!(rng.state, 0x87b4_597b);
        let land_strategics = place(&mut board, &stamps, &wonders, &starts, &budgets, &mut rng);
        WetDuelSeaStrategicEntry {
            board,
            wonders,
            stamps,
            budgets,
            rng,
            land_strategics,
        }
    }

    #[test]
    fn wet_duel_matches_stock_land_strategic_pass() {
        let WetDuelSeaStrategicEntry {
            board,
            wonders,
            stamps,
            budgets,
            rng,
            land_strategics: mut placed,
        } = wet_duel_at_sea_strategic_entry();
        assert_eq!(rng.state, 0x3565_13c6);
        assert_eq!(stamps.len(), 1);
        let continent = &stamps[0];
        assert_eq!(continent.id, ContinentId(27));
        assert_eq!(continent.plots.len(), 460);
        assert_eq!(placed.len(), 26);
        assert_eq!(
            placed.len(),
            budgets
                .land_strategic(
                    continent,
                    budgets.land_strategic_weights(1)[0],
                    ResourcePass::LandStrategic.catalog().iter().copied(),
                )
                .map(|quota| quota.plots)
                .sum::<usize>()
        );
        let expected = WET_DUEL_QUOTAS
            .into_iter()
            .flat_map(|(kind, count)| std::iter::repeat_n(kind, count));
        for ((plot, kind), expected_kind) in placed.iter().zip(expected) {
            assert_eq!(*kind, expected_kind);
            assert_eq!(board.get(*plot).unwrap().resource.as_ref(), Some(kind));
            assert!(wonder_allows_generated_resource(&wonders, &board, *plot));
        }

        let raw_id = |kind: &ResourceKind| match *kind {
            ResourceKind::Aluminum => 40,
            ResourceKind::Coal => 41,
            ResourceKind::Horses => 42,
            ResourceKind::Iron => 43,
            ResourceKind::Niter => 44,
            ResourceKind::Oil => 45,
            ResourceKind::Uranium => 46,
            _ => panic!("unexpected Land Strategic resource"),
        };
        let hash = |placements: &[(PlotId, ResourceKind)]| {
            placements
                .iter()
                .flat_map(|(plot, kind)| plot.0.to_le_bytes().into_iter().chain([raw_id(kind)]))
                .fold(0xcbf29ce484222325_u64, |hash, byte| {
                    (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
                })
        };
        assert_eq!(hash(&placed), 0xceee14f6f8130bb2);
        placed.sort_unstable_by_key(|(plot, _)| *plot);
        assert_eq!(hash(&placed), 0xa6ee71f16a212a58);
    }
}
