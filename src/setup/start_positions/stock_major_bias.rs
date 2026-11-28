use crate::{
    civilization::{StartBias, StartBiasTier, TieredStartBias},
    diplomacy::CityStateIdentity,
    hex::{Board, Hex},
    ids::PlotId,
    model::{Plot, Terrain},
    query::is_water,
    rng::Rng,
};
use std::{cmp::Reverse, collections::BTreeMap, ops::RangeInclusive};

const TIERS: [StartBiasTier; 5] = [
    StartBiasTier::One,
    StartBiasTier::Two,
    StartBiasTier::Three,
    StartBiasTier::Four,
    StartBiasTier::Five,
];

// Deletions leave holes in the native candidate arrays. A category with
// several hits compacts and can reorder the surviving sites.
type Candidates = BTreeMap<usize, PlotId>;

/// Assign the selected sites to land majors in slot order.
pub(in crate::setup) fn assign(
    board: &Board,
    rng: &mut Rng,
    sites: &[PlotId],
    biases: &[&[TieredStartBias]],
) -> Vec<Option<PlotId>> {
    let map = BiasMap::major(board);
    assign_to_seats(&map, rng, sites, biases.len(), |seat, tier| {
        biases[seat]
            .iter()
            .filter(|row| row.tier == tier)
            .map(|row| Target::Bias(&row.target))
            .collect()
    })
}

/// Assign the selected City-State sites in City-State seat order.
pub(super) fn assign_city_states(
    board: &Board,
    rng: &mut Rng,
    sites: &[PlotId],
    identities: &[CityStateIdentity],
    volcanoes: &[PlotId],
) -> Vec<Option<PlotId>> {
    let map = BiasMap {
        board,
        volcanoes,
        feature_terrain_offsets: -2..=1,
    };
    assign_to_seats(&map, rng, sites, identities.len(), |seat, tier| {
        if tier != StartBiasTier::One {
            return Vec::new();
        }
        const COAST: StartBias = StartBias::Coast;
        const DESERT: StartBias = StartBias::Terrain {
            terrain: Terrain::Desert,
            hills: Some(false),
        };
        use CityStateIdentity::{Mogadishu, NanMadol, Nazca, RapaNui};
        match identities[seat] {
            // Mogadishu inherits Lisbon's bias in Gathering Storm.
            Mogadishu | NanMadol => vec![Target::Bias(&COAST)],
            Nazca => vec![Target::Bias(&DESERT)],
            RapaNui => vec![Target::Volcano, Target::Bias(&COAST)],
            _ => Vec::new(),
        }
    })
}

fn assign_to_seats<'a>(
    map: &BiasMap<'_>,
    rng: &mut Rng,
    sites: &[PlotId],
    seat_count: usize,
    targets_in_tier: impl Fn(usize, StartBiasTier) -> Vec<Target<'a>>,
) -> Vec<Option<PlotId>> {
    let initial: Candidates = sites.iter().copied().enumerate().collect();
    let mut lists = vec![initial; seat_count];

    for tier in TIERS {
        let targets: Vec<_> = (0..seat_count)
            .map(|seat| targets_in_tier(seat, tier))
            .collect();
        let mut remaining: Vec<_> = targets
            .iter()
            .enumerate()
            .flat_map(|(seat, targets)| std::iter::repeat_n(seat, targets.len()))
            .collect();
        let mut participants = Vec::with_capacity(remaining.len());
        while let Some(index) = rng.below_u64(remaining.len() as u64) {
            participants.push(remaining.remove(index as usize));
        }

        for &seat in &participants {
            for category in Category::ORDER {
                let targets: Vec<_> = targets[seat]
                    .iter()
                    .copied()
                    .filter(|target| target.category() == category)
                    .collect();
                if !targets.is_empty() {
                    apply_category(map, &mut lists, seat, category, &targets);
                }
            }
        }

        if tier == StartBiasTier::Five {
            claim_remaining_keys(&mut lists);
        } else {
            for seat in participants {
                if lists[seat].len() > 1 {
                    let (_, &plot) = lists[seat].first_key_value().unwrap();
                    claim(&mut lists, seat, plot);
                }
            }
        }
    }

    fill_empty_lists(&mut lists, sites);
    lists
        .iter()
        .map(|list| list.first_key_value().map(|(_, &plot)| plot))
        .collect()
}

struct BiasMap<'a> {
    board: &'a Board,
    volcanoes: &'a [PlotId],
    feature_terrain_offsets: RangeInclusive<i32>,
}

impl<'a> BiasMap<'a> {
    fn major(board: &'a Board) -> Self {
        Self {
            board,
            volcanoes: &[],
            feature_terrain_offsets: -3..=2,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Category {
    Resource,
    Feature,
    Terrain,
    River,
}

impl Category {
    const ORDER: [Self; 4] = [Self::Resource, Self::Feature, Self::Terrain, Self::River];
}

#[derive(Clone, Copy)]
enum Target<'a> {
    Bias(&'a StartBias),
    Volcano,
}

impl Target<'_> {
    fn category(self) -> Category {
        match self {
            Self::Bias(StartBias::Resource(_)) => Category::Resource,
            Self::Bias(StartBias::Feature(_)) | Self::Volcano => Category::Feature,
            Self::Bias(StartBias::Terrain { .. } | StartBias::Coast) => Category::Terrain,
            Self::Bias(StartBias::River) => Category::River,
        }
    }

    fn matches(self, tile: &Plot, plot: PlotId, volcanoes: &[PlotId]) -> bool {
        match self {
            Self::Bias(StartBias::Coast) => tile.terrain == Terrain::Coast,
            Self::Bias(bias) => super::matches_tile(bias, tile),
            Self::Volcano => volcanoes.contains(&plot),
        }
    }
}

fn apply_category(
    map: &BiasMap<'_>,
    lists: &mut [Candidates],
    seat: usize,
    category: Category,
    targets: &[Target<'_>],
) {
    let board = map.board;
    if category == Category::River {
        if !filter_candidates(lists, seat, |site| river_score(board, site, -1..=0)) {
            filter_candidates(lists, seat, |site| river_score(board, site, -3..=2));
        }
        return;
    }

    filter_candidates(lists, seat, |site| {
        let matches = |plot| {
            board.get(plot).is_some_and(|tile| {
                targets
                    .iter()
                    .any(|target| target.matches(tile, plot, map.volcanoes))
            })
        };
        match category {
            Category::Resource => rectangle(board, site, -2..=2).any(matches).then_some(0),
            Category::Feature | Category::Terrain => {
                let center = usize::from(matches(site));
                let nearby = rectangle(board, site, map.feature_terrain_offsets.clone())
                    .filter(|&plot| plot != site && matches(plot))
                    .count();
                if category == Category::Feature {
                    (center + nearby > 0).then_some(nearby)
                } else {
                    (nearby > 0).then_some(center + nearby)
                }
            }
            Category::River => unreachable!(),
        }
    });
}

fn rectangle(
    board: &Board,
    site: PlotId,
    offsets: RangeInclusive<i32>,
) -> impl Iterator<Item = PlotId> {
    let geometry = board.geometry();
    geometry.hex(site).into_iter().flat_map(move |center| {
        let row_offsets = offsets.clone();
        offsets.clone().flat_map(move |dq| {
            row_offsets.clone().filter_map(move |dr| {
                geometry.id_at(Hex {
                    q: center.q + dq,
                    r: center.r + dr,
                })
            })
        })
    })
}

fn river_score(board: &Board, site: PlotId, offsets: RangeInclusive<i32>) -> Option<usize> {
    rectangle(board, site, offsets)
        .any(|plot| {
            if is_water(board.get(plot).unwrap()) {
                return false;
            }
            let mut neighbors = [PlotId(0); 6];
            board.has_border_river(plot)
                || board
                    .neighbors_into(plot, &mut neighbors)
                    .iter()
                    .any(|&other| {
                        board.is_river_crossing(plot, other) && !is_water(board.get(other).unwrap())
                    })
        })
        .then_some(0)
}

fn filter_candidates(
    lists: &mut [Candidates],
    seat: usize,
    mut score: impl FnMut(PlotId) -> Option<usize>,
) -> bool {
    let mut matches: Vec<_> = lists[seat]
        .iter()
        .filter_map(|(&key, &plot)| Some((key, plot, score(plot)?)))
        .collect();
    match matches.as_slice() {
        [] => return false,
        &[(key, plot, _)] => {
            lists[seat].retain(|&candidate, _| candidate == key);
            claim(lists, seat, plot);
        }
        _ => {
            matches.sort_by_key(|&(_, _, score)| Reverse(score));
            lists[seat] = matches
                .into_iter()
                .map(|(_, plot, _)| plot)
                .enumerate()
                .collect();
        }
    }
    true
}

fn claim(lists: &mut [Candidates], owner: usize, plot: PlotId) {
    for seat in 0..lists.len() {
        if seat == owner {
            continue;
        }
        if let Some(key) = lists[seat]
            .iter()
            .find_map(|(&key, &candidate)| (candidate == plot).then_some(key))
        {
            lists[seat].remove(&key);
            if lists[seat].len() == 1 {
                let (_, &single) = lists[seat].first_key_value().unwrap();
                claim(lists, seat, single);
            }
        }
    }
}

fn claim_remaining_keys(lists: &mut [Candidates]) {
    for seat in 0..lists.len() {
        if lists[seat].len() > 1 {
            let (&last_key, _) = lists[seat].last_key_value().unwrap();
            for key in 0..=last_key {
                if let Some(&plot) = lists[seat].get(&key) {
                    claim(lists, seat, plot);
                }
            }
        }
    }
}

fn fill_empty_lists(lists: &mut [Candidates], sites: &[PlotId]) {
    let mut leftover = sites.to_vec();
    for list in lists.iter() {
        if let Some(index) = leftover
            .iter()
            .position(|plot| list.values().any(|candidate| candidate == plot))
        {
            leftover.remove(index);
        }
    }
    let mut leftover = leftover.into_iter();
    for list in lists.iter_mut().filter(|list| list.is_empty()) {
        if let Some(plot) = leftover.next() {
            list.insert(0, plot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ResourceKind;
    use crate::{
        hex::{OwnedRiverEdge, RiverFlow, RiverSide},
        ids::RiverId,
        model::Feature,
    };

    fn at(board: &Board, q: i32, r: i32) -> PlotId {
        board.id_at(Hex { q, r }).unwrap()
    }

    fn tile(board: &mut Board, q: i32, r: i32) -> &mut Plot {
        let plot = at(board, q, r);
        board.get_mut(plot).unwrap()
    }

    fn candidates(sites: &[PlotId]) -> Candidates {
        sites.iter().copied().enumerate().collect()
    }

    #[test]
    fn resource_uses_wrapped_rectangles_center_and_encounter_order() {
        let mut board = Board::new(44, 26, true, Plot::default());
        let seam = at(&board, -5, 10);
        let centered = at(&board, 9, 10);
        let outside = at(&board, 19, 10);
        let different = at(&board, 29, 10);
        tile(&mut board, -7, 8).resource = Some(ResourceKind::Horses);
        tile(&mut board, 9, 10).resource = Some(ResourceKind::Horses);
        tile(&mut board, 22, 10).resource = Some(ResourceKind::Horses);
        tile(&mut board, 29, 10).resource = Some(ResourceKind::Iron);

        let mut lists = [candidates(&[different, centered, outside, seam])];
        apply_category(
            &BiasMap::major(&board),
            &mut lists,
            0,
            Category::Resource,
            &[Target::Bias(&StartBias::Resource(ResourceKind::Horses))],
        );
        assert_eq!(lists[0], candidates(&[centered, seam]));
    }

    #[test]
    fn feature_scores_exclude_center_and_count_each_matching_tile_once() {
        let mut board = Board::new(60, 26, true, Plot::default());
        let center_only = at(&board, 0, 12);
        let woods = at(&board, 10, 12);
        let rainforest = at(&board, 20, 12);
        let tied = at(&board, 30, 12);
        tile(&mut board, 0, 12).feature = Some(Feature::Woods);
        tile(&mut board, 10, 12).feature = Some(Feature::Woods);
        tile(&mut board, 7, 9).feature = Some(Feature::Woods);
        tile(&mut board, 20, 13).feature = Some(Feature::Rainforest);
        tile(&mut board, 21, 12).feature = Some(Feature::Rainforest);
        tile(&mut board, 30, 13).feature = Some(Feature::Rainforest);
        tile(&mut board, 33, 12).feature = Some(Feature::Woods);

        let mut lists = [candidates(&[center_only, tied, woods, rainforest])];
        apply_category(
            &BiasMap::major(&board),
            &mut lists,
            0,
            Category::Feature,
            &[
                Target::Bias(&StartBias::Feature(Feature::Woods)),
                Target::Bias(&StartBias::Feature(Feature::Woods)),
                Target::Bias(&StartBias::Feature(Feature::Rainforest)),
            ],
        );
        assert_eq!(
            lists[0],
            candidates(&[rainforest, tied, woods, center_only])
        );
    }

    #[test]
    fn terrain_requires_a_neighbor_and_counts_matching_center_and_exact_hills() {
        let mut board = Board::new(44, 26, true, Plot::default());
        let center_only = at(&board, 0, 12);
        let ranked_first = at(&board, 10, 12);
        let ranked_second = at(&board, 20, 12);
        let coast = at(&board, 30, 12);
        for (q, hills) in [(0, true), (1, false), (10, true), (11, true), (21, true)] {
            let plot = tile(&mut board, q, 12);
            plot.terrain = Terrain::Desert;
            plot.hills = hills;
        }
        tile(&mut board, 31, 12).terrain = Terrain::Coast;

        let all = candidates(&[center_only, ranked_second, ranked_first, coast]);
        let mut lists = [all.clone()];
        apply_category(
            &BiasMap::major(&board),
            &mut lists,
            0,
            Category::Terrain,
            &[Target::Bias(&StartBias::Terrain {
                terrain: Terrain::Desert,
                hills: Some(true),
            })],
        );
        assert_eq!(lists[0], candidates(&[ranked_first, ranked_second]));

        let mut lists = [all];
        apply_category(
            &BiasMap::major(&board),
            &mut lists,
            0,
            Category::Terrain,
            &[Target::Bias(&StartBias::Coast)],
        );
        assert_eq!(lists[0], [(3, coast)].into());
    }

    #[test]
    fn river_fallback_runs_only_without_near_land_crossings() {
        let mut board = Board::new(44, 26, true, Plot::default());
        let wet = at(&board, 0, 12);
        let far = at(&board, 10, 12);
        let near = at(&board, 20, 12);
        let water = at(&board, 1, 12);
        let far_a = at(&board, 11, 13);
        let far_b = at(&board, 12, 13);
        let near_b = at(&board, 21, 12);
        board.get_mut(water).unwrap().terrain = Terrain::Coast;
        assert!(board.set_river(wet, water, true));
        assert!(board.set_river(far_a, far_b, true));
        assert!(board.set_river(near, near_b, true));

        let mut lists = [candidates(&[wet, far, near])];
        let map = BiasMap::major(&board);
        apply_category(
            &map,
            &mut lists,
            0,
            Category::River,
            &[Target::Bias(&StartBias::River)],
        );
        assert_eq!(lists[0], [(2, near)].into());

        let mut lists = [candidates(&[wet, far])];
        apply_category(
            &map,
            &mut lists,
            0,
            Category::River,
            &[Target::Bias(&StartBias::River)],
        );
        assert_eq!(lists[0], [(1, far)].into());

        let border = at(&board, 10, 25);
        board.register_native_river_edge(
            OwnedRiverEdge {
                owner: border,
                side: RiverSide::Southwest,
            },
            RiverFlow::South,
            RiverId(0),
        );
        assert_eq!(river_score(&board, border, -1..=0), Some(0));
    }

    #[test]
    fn categories_apply_in_stock_order_to_the_live_list() {
        use StartBiasTier::One;
        let mut board = Board::new(60, 26, true, Plot::default());
        let sites = [0, 10, 20, 30].map(|q| at(&board, q, 12));
        tile(&mut board, 0, 12).resource = Some(ResourceKind::Horses);
        tile(&mut board, 10, 12).feature = Some(Feature::Woods);
        tile(&mut board, 21, 12).terrain = Terrain::Desert;
        let riverbank = at(&board, 31, 12);
        assert!(board.set_river(sites[3], riverbank, true));
        let targets = [
            StartBias::River,
            StartBias::Terrain {
                terrain: Terrain::Desert,
                hills: None,
            },
            StartBias::Feature(Feature::Woods),
            StartBias::Resource(ResourceKind::Horses),
        ]
        .map(|target| TieredStartBias { tier: One, target });

        for (last, &expected) in sites.iter().rev().enumerate() {
            let mut rng = Rng::stock_gameplay(2);
            assert_eq!(
                assign(&board, &mut rng, &sites, &[&targets[..=last]]),
                [Some(expected)]
            );
        }
    }

    #[test]
    fn duplicate_rows_preserve_shuffle_weight_and_draw_count() {
        let mut board = Board::new(44, 26, true, Plot::default());
        let sites = [at(&board, 0, 12), at(&board, 10, 12)];
        tile(&mut board, 1, 12).terrain = Terrain::Coast;
        tile(&mut board, 11, 12).terrain = Terrain::Coast;
        let row = TieredStartBias {
            tier: StartBiasTier::Three,
            target: StartBias::Coast,
        };
        let mut rng = Rng::stock_gameplay(2);
        assert_eq!(
            assign(
                &board,
                &mut rng,
                &sites,
                &[&[row.clone(), row.clone()], &[row]]
            ),
            sites.map(Some)
        );
        assert_eq!(rng.state, 0xa7ffa149);
    }

    #[test]
    fn city_state_biases_use_the_minor_scan_and_count_each_row() {
        let mut board = Board::new(44, 26, true, Plot::default());
        let outside = at(&board, 0, 12);
        let inside = at(&board, 10, 12);
        let sites = [outside, inside];
        let volcanoes = [at(&board, 2, 12), at(&board, 8, 12)];
        let mut rng = Rng::stock_gameplay(2);
        let mut expected_rng = rng.clone();
        expected_rng.next_u64();
        expected_rng.next_u64();
        assert_eq!(
            assign_city_states(
                &board,
                &mut rng,
                &sites,
                &[CityStateIdentity::RapaNui],
                &volcanoes
            ),
            [Some(inside)]
        );
        assert_eq!(rng, expected_rng);

        let desert_hills = tile(&mut board, 1, 12);
        desert_hills.terrain = Terrain::Desert;
        desert_hills.hills = true;
        tile(&mut board, 0, 12).terrain = Terrain::Desert;
        tile(&mut board, 8, 12).terrain = Terrain::Desert;
        expected_rng.next_u64();
        assert_eq!(
            assign_city_states(
                &board,
                &mut rng,
                &sites,
                &[CityStateIdentity::Nazca],
                &volcanoes
            ),
            [Some(inside)]
        );
        assert_eq!(rng, expected_rng);

        tile(&mut board, 2, 12).terrain = Terrain::Coast;
        tile(&mut board, 11, 12).terrain = Terrain::Coast;
        for identity in [CityStateIdentity::Mogadishu, CityStateIdentity::NanMadol] {
            expected_rng.next_u64();
            assert_eq!(
                assign_city_states(&board, &mut rng, &sites, &[identity], &[]),
                [Some(inside)]
            );
            assert_eq!(rng, expected_rng);
        }
    }

    #[test]
    fn unbiased_city_state_fallback_uses_live_candidate_keys() {
        let board = Board::new(44, 26, true, Plot::default());
        let mut rng = Rng::stock_gameplay(2);
        let sites: [PlotId; 12] = std::array::from_fn(|i| PlotId(i as u32));
        let identities = [CityStateIdentity::Brussels; 12];
        for (count, expected) in [
            (3, vec![sites[0], sites[2], sites[1]]),
            (4, sites[..4].to_vec()),
            (12, sites.to_vec()),
        ] {
            assert_eq!(
                assign_city_states(&board, &mut rng, &sites[..count], &identities[..count], &[]),
                expected.into_iter().map(Some).collect::<Vec<_>>()
            );
        }
        assert_eq!(rng, Rng::stock_gameplay(2));
    }

    #[test]
    fn wet_duel_america_japan_roster_consumes_one_draw() {
        let board = Board::new(44, 26, true, Plot::default());
        let japan = [TieredStartBias {
            tier: StartBiasTier::Three,
            target: StartBias::Coast,
        }];
        let mut rng = Rng::stock_gameplay(0xa653678a);
        let sites = [PlotId(741), PlotId(677)];
        assert!(
            assign(&board, &mut rng, &sites, &[&[], &japan])
                .iter()
                .all(Option::is_some)
        );
        assert_eq!(rng.state, 0x59cb51fb);
    }

    #[test]
    fn claims_recurse_immediately_and_last_tier_visits_only_live_keys() {
        let [a, b, c] = [PlotId(0), PlotId(1), PlotId(2)];
        let mut lists = [candidates(&[a, b]), candidates(&[a, b])];
        claim_remaining_keys(&mut lists);
        assert_eq!(lists, [[(0, a)].into(), [(1, b)].into()]);

        let mut lists = [
            candidates(&[a, b]),
            candidates(&[a, b]),
            candidates(&[a, b]),
        ];
        claim(&mut lists, 0, a);
        assert_eq!(
            lists,
            [[(0, a)].into(), Candidates::new(), Candidates::new()]
        );

        let mut lists = [
            candidates(&[a, b]),
            candidates(&[a, b]),
            candidates(&[a, c]),
        ];
        claim(&mut lists, 0, a);
        assert_eq!(lists, [[(0, a)].into(), [(1, b)].into(), [(1, c)].into()]);

        claim(&mut lists, 1, a);
        assert!(lists[0].is_empty());
    }

    #[test]
    fn safety_net_reserves_one_original_site_per_nonempty_slot() {
        let [a, b, c] = [PlotId(0), PlotId(1), PlotId(2)];
        let mut lists = [
            Candidates::new(),
            candidates(&[b, a]),
            candidates(&[c, b]),
            Candidates::new(),
        ];
        fill_empty_lists(&mut lists, &[a, b, c]);
        assert_eq!(
            lists,
            [
                candidates(&[c]),
                candidates(&[b, a]),
                candidates(&[c, b]),
                Candidates::new()
            ]
        );
    }
}
