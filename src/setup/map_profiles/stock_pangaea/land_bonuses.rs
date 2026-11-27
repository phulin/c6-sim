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
    let bonus = match kind.as_str() {
        "bananas" => Bananas,
        "cattle" => Cattle,
        "copper" => Copper,
        "deer" => Deer,
        "rice" => Rice,
        "sheep" => Sheep,
        "stone" => Stone,
        "wheat" => Wheat,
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
        geography::{ContinentStamp, NaturalWonder},
        ids::CityId,
        model::ResourceKind,
        setup::{MapProfile, Resources, StartPosition},
    };

    #[test]
    fn selects_feature_or_bare_terrain_admission_for_each_type() {
        use Feature::*;
        use LandBonus::*;
        use Terrain::*;

        let sites: &[(Terrain, bool, Option<Feature>, &[LandBonus])] = &[
            (Grassland, false, None, &[Cattle, Rice, Stone]),
            (Grassland, true, None, &[Copper, Sheep, Stone]),
            (Desert, false, None, &[]),
            (Desert, true, None, &[Copper, Sheep]),
            (Plains, false, None, &[Wheat]),
            (Plains, true, None, &[Copper, Sheep]),
            (Tundra, false, None, &[Deer]),
            (Tundra, true, None, &[Copper, Deer, Sheep]),
            (Snow, false, None, &[]),
            (Snow, true, None, &[Copper]),
            (Mountain, true, None, &[]),
            (Coast, false, None, &[]),
            (Grassland, true, Some(Rainforest), &[Bananas]),
            (Plains, false, Some(Woods), &[Deer]),
            (Grassland, false, Some(Marsh), &[Rice]),
            (Grassland, false, Some(Floodplains), &[Rice]),
            (Plains, false, Some(Floodplains), &[Wheat]),
            (Desert, false, Some(Floodplains), &[Wheat]),
            (Grassland, false, Some(Geothermal), &[]),
        ];
        for &(terrain, hills, feature, expected) in sites {
            let plot = Plot {
                terrain,
                hills,
                feature,
                ..Plot::default()
            };
            let actual: Vec<_> = LandBonus::CATALOG
                .into_iter()
                .filter(|&bonus| accepts(bonus, &plot))
                .collect();
            assert_eq!(actual, expected, "{terrain:?} {hills} {feature:?}");
        }
    }

    #[test]
    fn global_count_counts_overlapping_types_once_and_tests_local_exclusions() {
        let mut board = Board::new(
            18,
            5,
            true,
            Plot {
                terrain: Terrain::Ocean,
                ..Plot::default()
            },
        );
        let sites = [37, 39, 41, 43, 45, 47, 49].map(PlotId);
        for plot in sites {
            board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
        }
        board.get_mut(sites[0]).unwrap().river = true;
        board.get_mut(PlotId(36)).unwrap().feature = Some(Feature::Ice);
        board.get_mut(sites[1]).unwrap().city = Some(CityId(0));
        board.get_mut(sites[2]).unwrap().resource = Some("wheat".into());
        board.get_mut(sites[6]).unwrap().hills = true;
        let starts = BTreeSet::from([sites[3]]);
        let wonders = BTreeMap::from([
            (
                WonderId(0),
                WonderInstance {
                    kind: NaturalWonder::CraterLake,
                    tiles: BTreeSet::from([sites[4], PlotId(48)]),
                },
            ),
            (
                WonderId(1),
                WonderInstance {
                    kind: NaturalWonder::TorresDelPaine,
                    tiles: BTreeSet::from([PlotId(46)]),
                },
            ),
        ]);

        assert_eq!(
            count_candidates(&board, &LandBonus::CATALOG, &wonders, &starts),
            (2, [0, 1, 1, 0, 0, 0, 1, 1, 2, 0]),
        );
    }

    #[test]
    fn live_rescan_rolls_column_first_and_scores_six_adjacent_deposits() {
        let mut board = Board::new(
            9,
            7,
            false,
            Plot {
                terrain: Terrain::Ocean,
                ..Plot::default()
            },
        );
        let first = PlotId(37);
        let second = PlotId(24);
        for plot in [first, second] {
            board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
        }
        for neighbor in board.neighbors(first) {
            board.get_mut(neighbor).unwrap().resource = Some("deer".into());
        }
        let mut rng = Rng::stock_gameplay(191);
        let mut expected = rng.clone();
        let first_score = 300_000 + 4620 * expected.native_below(100);
        let second_score = 2_100_000 + 4620 * expected.native_below(100);
        let ranked = rank_candidates(
            &board,
            LandBonus::Cattle,
            &BTreeMap::new(),
            &BTreeSet::new(),
            &mut rng,
        );
        assert_eq!(rng, expected);
        assert_eq!(
            ranked
                .into_iter()
                .map(|entry| (entry.value, entry.score))
                .collect::<Vec<_>>(),
            [(second, second_score), (first, first_score)]
        );
        board.get_mut(second).unwrap().resource = Some("rice".into());
        expected.native_below(100);
        let ranked = rank_candidates(
            &board,
            LandBonus::Cattle,
            &BTreeMap::new(),
            &BTreeSet::new(),
            &mut rng,
        );
        assert_eq!(rng, expected);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].value, first);
    }

    #[test]
    fn still_scores_eligible_plots_when_the_quota_is_zero() {
        let mut board = Board::new(1, 1, false, Plot::default());
        let mut rng = Rng::stock_gameplay(191);
        let budgets = StockResourceBudgets::new(
            Resources::Standard,
            MapProfile::Pangaea,
            StartPosition::Standard,
            &mut rng,
        );
        assert!(
            place(
                &mut board,
                &BTreeMap::new(),
                &BTreeSet::new(),
                &budgets,
                &mut rng
            )
            .is_empty()
        );
        let mut expected = Rng::stock_gameplay(191);
        for bound in (1..=8).rev().chain([100; 3]) {
            expected.native_below(bound);
        }
        assert_eq!(rng, expected);
    }

    #[test]
    fn wet_duel_shuffles_then_ranks_by_raw_resource_indices() {
        use LandBonus::*;

        let WetDuelLandBonusEntry {
            board,
            wonders,
            mut rng,
            ..
        } = wet_duel_at_land_bonus_entry();
        assert_eq!(rng.state, 0xeb5d_3895);
        let mut expected = rng.clone();
        let offsets: Vec<_> = (1..=8)
            .rev()
            .map(|bound| expected.native_below(bound))
            .collect();
        assert_eq!(offsets, [1, 1, 3, 2, 2, 2, 1, 0]);
        let shuffled = shuffle_types(&mut rng);
        assert_eq!(rng, expected);
        assert_eq!(
            shuffled,
            [Cattle, Copper, Sheep, Rice, Stone, Wheat, Deer, Bananas]
        );
        let (union_count, counts) = count_candidates(&board, &shuffled, &wonders, &BTreeSet::new());
        assert_eq!(union_count, 342);
        assert_eq!(&counts[1..=8], &[51, 65, 0, 101, 0, 82, 53, 85]);
        assert_eq!(
            rank_types(shuffled, &counts).collect::<Vec<_>>(),
            [Sheep, Stone, Cattle, Deer, Copper, Wheat, Bananas, Rice]
        );
    }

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
            ("sheep", 7, 5),
            ("stone", 8, 12),
            ("cattle", 1, 7),
            ("deer", 4, 5),
            ("copper", 2, 5),
            ("wheat", 9, 12),
            ("bananas", 0, 5),
            ("rice", 6, 7),
        ];
        assert_eq!(land_bonuses.len(), 58);
        let quotas: BTreeMap<_, _> = budgets
            .land_bonus(342)
            .map(|quota| (quota.resource, quota.plots))
            .collect();
        let mut rest = land_bonuses.as_slice();
        for (kind, _, plots) in types {
            assert_eq!(quotas[&ResourceKind::from(kind)], plots);
            let (block, remaining) = rest.split_at(plots);
            for (plot, resource) in block {
                assert_eq!(resource.as_str(), kind);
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
                        .find(|(kind, _, _)| *kind == resource.as_str())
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
