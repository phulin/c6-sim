use super::{ResourcePlacements, record_resource_placement};
use super::{
    columns,
    natural_wonders::{Ranked, rank},
};
use crate::{
    geography::{WonderId, WonderInstance, wonder_allows_generated_resource},
    hex::Board,
    ids::PlotId,
    model::{Feature, Plot, ResourceKind, Terrain},
    rng::Rng,
    setup::resource_options::stock_budgets::StockResourceBudgets,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LandBonus {
    Bananas,
    Cattle,
    Copper,
    Deer,
    Rice,
    Sheep,
    Stone,
    Wheat,
}

impl LandBonus {
    // Catalog order also indexes the quotas returned by StockResourceBudgets.
    const CATALOG: [Self; 8] = [
        Self::Bananas,
        Self::Cattle,
        Self::Copper,
        Self::Deer,
        Self::Rice,
        Self::Sheep,
        Self::Stone,
        Self::Wheat,
    ];

    fn native_index(self) -> usize {
        [0, 1, 2, 4, 6, 7, 8, 9][self as usize]
    }
}

/// Place Land Bonuses after Sea Strategics, while all deposits have quantity one.
pub(super) fn place(
    board: &mut Board,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    starts: &BTreeSet<PlotId>,
    budgets: &StockResourceBudgets,
    rng: &mut Rng,
) -> ResourcePlacements {
    let shuffled = shuffle_types(rng);
    let (eligible_plots, counts) = count_candidates(board, &shuffled, wonders, starts);
    let ordered = rank_types(shuffled, &counts);
    let quotas: Vec<_> = budgets.land_bonus(eligible_plots).collect();

    let mut placed = ResourcePlacements::default();
    for bonus in ordered {
        let quota = &quotas[bonus as usize];
        let candidates = rank_candidates(board, bonus, wonders, starts, rng);
        for candidate in candidates.into_iter().take(quota.plots) {
            let plot = candidate.value;
            board.get_mut(plot).unwrap().resource = Some(quota.resource.clone());
            record_resource_placement(&mut placed, plot, &quota.resource);
        }
    }
    placed
}

fn shuffle_types(rng: &mut Rng) -> Vec<LandBonus> {
    let mut remaining = LandBonus::CATALOG.to_vec();
    (0..remaining.len())
        .map(|_| {
            let index = rng.native_below(remaining.len() as u16) as usize;
            remaining.remove(index)
        })
        .collect()
}

fn count_candidates(
    board: &Board,
    shuffled: &[LandBonus],
    wonders: &BTreeMap<WonderId, WonderInstance>,
    starts: &BTreeSet<PlotId>,
) -> (usize, [u32; 10]) {
    let mut union_count = 0;
    let mut counts = [0; 10];
    for plot in board.ids() {
        let Some(tile) = eligible_plot(board, plot, wonders, starts) else {
            continue;
        };
        let mut any = false;
        for &bonus in shuffled {
            if accepts(bonus, tile) {
                counts[bonus.native_index()] += 1;
                any = true;
            }
        }
        union_count += usize::from(any);
    }
    (union_count, counts)
}

fn rank_types(shuffled: Vec<LandBonus>, counts: &[u32; 10]) -> impl Iterator<Item = LandBonus> {
    let mut entries: Vec<_> = shuffled
        .into_iter()
        .zip(&counts[1..=8])
        .map(|(bonus, &count)| Ranked {
            value: bonus,
            // The stock lookup uses one-based shuffle position as a raw resource
            // index. Reverse the scores to sort the counts in ascending order.
            score: u32::MAX - count,
        })
        .collect();
    rank(&mut entries);
    entries.into_iter().map(|entry| entry.value)
}

fn rank_candidates(
    board: &Board,
    bonus: LandBonus,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    starts: &BTreeSet<PlotId>,
    rng: &mut Rng,
) -> Vec<Ranked<PlotId>> {
    let mut candidates = Vec::new();
    let mut neighbor_buffer = [PlotId(0); 6];
    for (_, _, index) in columns(board.width as usize, board.height as usize) {
        let plot = PlotId(index as u32);
        if !eligible_plot(board, plot, wonders, starts).is_some_and(|tile| accepts(bonus, tile)) {
            continue;
        }
        let adjacent_quantity = board
            .neighbors_into(plot, &mut neighbor_buffer)
            .iter()
            .filter(|&&neighbor| board.get(neighbor).unwrap().resource.is_some())
            .count() as u32;
        let roll = rng.native_below(100);
        candidates.push(Ranked {
            value: plot,
            score: bonus_score(adjacent_quantity, roll),
        });
    }
    rank(&mut candidates);
    candidates
}

pub(super) fn bonus_score(adjacent_quantity: u32, roll: u32) -> u32 {
    // Scale 500 / ((1 + quantity) * 1.1) + roll by 4620 so that the
    // fractional bases compare exactly for all six neighboring plots.
    2_100_000 / (1 + adjacent_quantity) + 4620 * roll
}

pub(super) fn eligible_plot<'a>(
    board: &'a Board,
    plot: PlotId,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    starts: &BTreeSet<PlotId>,
) -> Option<&'a Plot> {
    let tile = board.get(plot).unwrap();
    (tile.resource.is_none()
        && tile.city.is_none()
        && !starts.contains(&plot)
        && wonder_allows_generated_resource(wonders, board, plot))
    .then_some(tile)
}

pub(super) fn accepts_kind(kind: &ResourceKind, plot: &Plot) -> bool {
    use LandBonus::*;
    let bonus = match *kind {
        ResourceKind::Bananas => Bananas,
        ResourceKind::Cattle => Cattle,
        ResourceKind::Copper => Copper,
        ResourceKind::Deer => Deer,
        ResourceKind::Rice => Rice,
        ResourceKind::Sheep => Sheep,
        ResourceKind::Stone => Stone,
        ResourceKind::Wheat => Wheat,
        _ => return false,
    };
    accepts(bonus, plot)
}

fn accepts(bonus: LandBonus, plot: &Plot) -> bool {
    use Feature::*;
    use LandBonus::*;
    use Terrain::*;

    if let Some(feature) = plot.feature {
        return match (bonus, feature) {
            (Bananas, Rainforest) | (Deer, Woods) | (Rice, Marsh) => true,
            (Rice, Floodplains) => plot.terrain == Grassland,
            (Wheat, Floodplains) => matches!(plot.terrain, Desert | Plains),
            _ => false,
        };
    }

    let terrain = (plot.terrain, plot.hills);
    match bonus {
        Bananas => false,
        Cattle | Rice => terrain == (Grassland, false),
        Copper => matches!(terrain, (Desert | Grassland | Plains | Snow | Tundra, true)),
        Deer => plot.terrain == Tundra,
        Sheep => matches!(terrain, (Desert | Grassland | Plains | Tundra, true)),
        Stone => plot.terrain == Grassland,
        Wheat => terrain == (Plains, false),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::sea_luxuries::tests::{WetDuelLandBonusEntry, wet_duel_at_land_bonus_entry};
    use super::*;
    use crate::{
        geography::ContinentStamp,
        model::ResourceKind,
    };

    pub(in crate::setup::map_profiles::stock_pangaea) struct WetDuelSeaBonusEntry {
        pub board: Board,
        pub wonders: BTreeMap<WonderId, WonderInstance>,
        pub stamps: Vec<ContinentStamp>,
        pub budgets: StockResourceBudgets,
        pub rng: Rng,
        pub land_bonuses: Vec<(PlotId, ResourceKind)>,
    }

    pub(in crate::setup::map_profiles::stock_pangaea) fn wet_duel_at_sea_bonus_entry()
    -> WetDuelSeaBonusEntry {
        let WetDuelLandBonusEntry {
            mut board,
            wonders,
            stamps,
            budgets,
            mut rng,
            ..
        } = wet_duel_at_land_bonus_entry();
        let land_bonuses = place(&mut board, &wonders, &BTreeSet::new(), &budgets, &mut rng);
        assert_eq!(rng.state, 0x9a63_0820);
        WetDuelSeaBonusEntry {
            board,
            wonders,
            stamps,
            budgets,
            rng,
            land_bonuses,
        }
    }

    #[test]
    fn wet_duel_matches_stock_land_bonus_setters_and_rng() {
        let WetDuelSeaBonusEntry {
            board,
            wonders,
            stamps,
            budgets,
            rng,
            mut land_bonuses,
        } = wet_duel_at_sea_bonus_entry();
        assert_eq!(stamps.len(), 1);
        assert!(!wonders.is_empty());
        let mut expected = Rng::stock_gameplay(917431);
        for _ in 0..345397 {
            expected.next_u64();
        }
        assert_eq!(rng, expected);

        let types = [
            (ResourceKind::Sheep, 7, 5),
            (ResourceKind::Stone, 8, 12),
            (ResourceKind::Cattle, 1, 7),
            (ResourceKind::Deer, 4, 5),
            (ResourceKind::Copper, 2, 5),
            (ResourceKind::Wheat, 9, 12),
            (ResourceKind::Bananas, 0, 5),
            (ResourceKind::Rice, 6, 7),
        ];
        assert_eq!(land_bonuses.len(), 58);
        let quotas: BTreeMap<_, _> = budgets
            .land_bonus(342)
            .map(|quota| (quota.resource, quota.plots))
            .collect();
        let mut rest = land_bonuses.as_slice();
        for (kind, _, plots) in types {
            assert_eq!(quotas[&kind], plots);
            let (block, remaining) = rest.split_at(plots);
            for (plot, resource) in block {
                assert_eq!(*resource, kind);
                assert_eq!(board.get(*plot).unwrap().resource.as_ref(), Some(resource));
            }
            rest = remaining;
        }
        assert!(rest.is_empty());

        let digest = |placements: &[(PlotId, ResourceKind)]| {
            placements
                .iter()
                .flat_map(|(plot, resource)| {
                    let (_, native, _) = types
                        .iter()
                        .find(|(kind, _, _)| *kind == *resource)
                        .unwrap();
                    plot.0.to_le_bytes().into_iter().chain([*native])
                })
                .fold(0xcbf29ce484222325_u64, |hash, byte| {
                    (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
                })
        };
        assert_eq!(digest(&land_bonuses), 0xda921b4c424a2693);
        land_bonuses.sort_unstable_by_key(|(plot, _)| *plot);
        assert_eq!(digest(&land_bonuses), 0x9ac79a542e03439f);
    }
}
