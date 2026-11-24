use super::natural_wonders::{Ranked, rank};
use crate::{
    geography::{ContinentStamp, WonderId, WonderInstance, wonder_allows_generated_resource},
    hex::Board,
    ids::PlotId,
    model::{Feature, Plot, ResourceKind, Terrain},
    rng::Rng,
    setup::resource_options::stock_budgets::{ResourceQuota, StockResourceBudgets},
};
use std::collections::{BTreeMap, BTreeSet};

/// Places Land Strategics after Sea Luxuries on a stock map with one in-use continent.
pub(super) fn place(
    board: &mut Board,
    continent: &ContinentStamp,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    starts: &BTreeSet<PlotId>,
    budgets: &StockResourceBudgets,
    rng: &mut Rng,
) -> Vec<(PlotId, ResourceKind)> {
    assert!(!continent.plots.is_empty());
    // The one-entry continent distribution array still consumes a shuffle draw.
    rng.native_below(1);
    let quotas = shuffle_and_rank_types(budgets.land_strategic(continent, 0), rng);
    let mut plots = continent.plots.clone();
    plots.sort_unstable();

    let mut placed = Vec::new();
    for quota in quotas {
        let candidates = rank_candidates(board, &plots, &quota.resource, wonders, starts, rng);
        for candidate in candidates.into_iter().take(quota.plots) {
            board.get_mut(candidate.value).unwrap().resource = Some(quota.resource.clone());
            placed.push((candidate.value, quota.resource.clone()));
        }
    }
    placed
}

fn shuffle_and_rank_types(
    quotas: impl Iterator<Item = ResourceQuota>,
    rng: &mut Rng,
) -> Vec<ResourceQuota> {
    let mut unshuffled: Vec<_> = quotas.collect();
    let mut entries: Vec<_> = (0..unshuffled.len())
        .map(|_| {
            let index = rng.native_below(unshuffled.len() as u16) as usize;
            // The stock sort looks up positions 1 through 7 against resource
            // IDs 40 through 46. All keys fall back to zero.
            Ranked {
                value: unshuffled.remove(index),
                score: 0,
            }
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

fn accepts(kind: &ResourceKind, plot: &Plot) -> bool {
    use Feature::*;
    use Terrain::*;

    let resource = kind.as_str();
    if let Some(feature) = plot.feature {
        return match feature {
            Woods => matches!(resource, "coal" | "uranium"),
            Rainforest => matches!(resource, "aluminum" | "uranium"),
            Marsh => resource == "oil",
            Floodplains => match plot.terrain {
                Desert => resource == "oil",
                Grassland | Plains => resource == "niter",
                _ => false,
            },
            _ => false,
        };
    }

    let ground = (plot.terrain, plot.hills);
    match resource {
        "aluminum" => matches!(ground, (Desert, _) | (Plains, false)),
        "coal" => matches!(ground, (Grassland | Plains, true)),
        "horses" => matches!(ground, (Grassland | Plains, false)),
        "iron" => matches!(ground, (Desert | Grassland | Plains | Tundra, true)),
        "niter" => matches!(ground, (Desert | Grassland | Plains | Tundra, false)),
        "oil" => matches!(ground, (Coast | Desert | Snow | Tundra, false)),
        "uranium" => matches!(plot.terrain, Desert | Grassland | Plains | Snow | Tundra),
        _ => false,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{
        geography::{ContinentId, NaturalWonder},
        ids::CityId,
        model::MapSize,
        setup::{
            MapProfile, Resources, StartPosition, resource_options::stock_budgets::SeaResourceSlots,
        },
    };

    const WET_DUEL_QUOTAS: [(&str, usize); 7] = [
        ("iron", 4),
        ("horses", 5),
        ("aluminum", 3),
        ("oil", 4),
        ("coal", 4),
        ("niter", 4),
        ("uranium", 2),
    ];

    #[test]
    fn distribution_draw_precedes_catalog_shuffle_and_type_rank() {
        let continent = ContinentStamp {
            id: ContinentId(27),
            name: "Nena",
            plots: (0..460).map(PlotId).collect(),
        };
        let mut rng = Rng::stock_gameplay(0x87b4_597b);
        let budgets = StockResourceBudgets::new(
            Resources::Standard,
            MapProfile::Pangaea,
            StartPosition::Standard,
            &mut rng,
        );
        rng.native_below(1);
        assert_eq!(rng.state, 0x2b2f_c398);
        let mut expected = rng.clone();
        for (bound, offset) in (1..=7).rev().zip([5, 1, 3, 1, 0, 0, 0]) {
            assert_eq!(expected.native_below(bound), offset);
        }
        let quotas = shuffle_and_rank_types(budgets.land_strategic(&continent, 0), &mut rng);
        assert_eq!(rng, expected);
        assert_eq!(
            quotas
                .iter()
                .map(|quota| (quota.resource.as_str(), quota.plots))
                .collect::<Vec<_>>(),
            WET_DUEL_QUOTAS,
        );
    }

    #[test]
    fn terrain_and_live_features_use_separate_admission_tables() {
        use Feature::*;
        use Terrain::*;

        let cases = [
            ("aluminum", Desert, true, None, true),
            ("aluminum", Plains, true, None, false),
            ("aluminum", Grassland, false, Some(Rainforest), true),
            ("coal", Plains, true, None, true),
            ("coal", Plains, false, Some(Woods), true),
            ("coal", Grassland, true, Some(Rainforest), false),
            ("horses", Grassland, false, None, true),
            ("horses", Grassland, false, Some(Woods), false),
            ("iron", Tundra, true, None, true),
            ("iron", Snow, true, None, false),
            ("niter", Tundra, false, None, true),
            ("niter", Plains, false, Some(Floodplains), true),
            ("niter", Desert, false, Some(Floodplains), false),
            ("oil", Desert, false, Some(Floodplains), true),
            ("oil", Plains, false, Some(Floodplains), false),
            ("oil", Grassland, false, Some(Marsh), true),
            ("oil", Coast, false, None, true),
            ("oil", Coast, false, Some(Ice), false),
            ("oil", Coast, false, Some(Reef), false),
            ("oil", Ocean, false, None, false),
            ("uranium", Snow, true, None, true),
            ("uranium", Mountain, false, None, false),
            ("uranium", Coast, false, None, false),
        ];
        for (kind, terrain, hills, feature, accepted) in cases {
            let tile = Plot {
                terrain,
                hills,
                feature,
                river: true,
                ..Plot::default()
            };
            assert_eq!(
                accepts(&kind.into(), &tile),
                accepted,
                "{kind} on {terrain:?}, hills = {hills}, feature = {feature:?}"
            );
        }
    }

    #[test]
    fn adjacent_deposit_limit_applies_after_rng_and_ice_neighbors_allow_a_roll() {
        use Terrain::*;

        let mut board = Board::new(
            36,
            5,
            false,
            Plot {
                terrain: Ocean,
                ..Plot::default()
            },
        );
        let plots: Vec<_> = (2..36).step_by(4).map(|x| PlotId(72 + x)).collect();
        for &plot in &plots {
            board.get_mut(plot).unwrap().terrain = Desert;
        }
        board.get_mut(plots[0]).unwrap().terrain = Coast;
        let one_deposit = board.neighbors(plots[1])[0];
        board.get_mut(one_deposit).unwrap().resource = Some("silver".into());
        for &neighbor in &board.neighbors(plots[2])[..2] {
            board.get_mut(neighbor).unwrap().resource = Some("silver".into());
        }
        let ice = board.neighbors(plots[3])[0];
        board.get_mut(ice).unwrap().feature = Some(Feature::Ice);
        let paine = board.neighbors(plots[4])[0];
        let wonders = BTreeMap::from([
            (
                WonderId(0),
                WonderInstance {
                    kind: NaturalWonder::TorresDelPaine,
                    tiles: BTreeSet::from([paine]),
                },
            ),
            (
                WonderId(1),
                WonderInstance {
                    kind: NaturalWonder::CraterLake,
                    tiles: BTreeSet::from([plots[5]]),
                },
            ),
        ]);
        let starts = BTreeSet::from([plots[6]]);
        board.get_mut(plots[7]).unwrap().city = Some(CityId(0));
        board.get_mut(plots[8]).unwrap().resource = Some("silver".into());

        let mut rng = Rng::stock_gameplay(947);
        let mut expected = rng.clone();
        let coast_roll = expected.native_below(100);
        let neighbor_roll = expected.native_below(100);
        expected.native_below(100);
        let ice_neighbor_roll = expected.native_below(100);
        let mut candidates: Vec<_> =
            rank_candidates(&board, &plots, &"oil".into(), &wonders, &starts, &mut rng)
                .into_iter()
                .map(|candidate| (candidate.value, candidate.score))
                .collect();
        assert_eq!(rng, expected);
        candidates.sort_unstable_by_key(|&(plot, _)| plot);
        assert_eq!(
            candidates,
            [
                (plots[0], 100 + 3 * coast_roll),
                (plots[1], 50 + 3 * neighbor_roll),
                (plots[3], 100 + 3 * ice_neighbor_roll),
            ]
        );
    }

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
        place_sea_luxuries(
            &mut board, &wonders, &starts, &budgets, slots, 0.0, &mut rng,
        );
        assert_eq!(rng.state, 0x87b4_597b);
        let [continent] = &stamps[..] else {
            panic!("expected one in-use continent");
        };

        let land_strategics = place(&mut board, continent, &wonders, &starts, &budgets, &mut rng);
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
        let continent = &stamps[0];
        assert_eq!(continent.id, ContinentId(27));
        assert_eq!(continent.plots.len(), 460);
        assert_eq!(placed.len(), 26);
        assert_eq!(
            placed.len(),
            budgets
                .land_strategic(continent, 0)
                .map(|quota| quota.plots)
                .sum::<usize>()
        );
        let expected = WET_DUEL_QUOTAS
            .into_iter()
            .flat_map(|(kind, count)| std::iter::repeat_n(kind, count));
        for ((plot, kind), expected_kind) in placed.iter().zip(expected) {
            assert_eq!(kind.as_str(), expected_kind);
            assert_eq!(board.get(*plot).unwrap().resource.as_ref(), Some(kind));
            assert!(wonder_allows_generated_resource(&wonders, &board, *plot));
        }

        let raw_id = |kind: &ResourceKind| match kind.as_str() {
            "aluminum" => 40,
            "coal" => 41,
            "horses" => 42,
            "iron" => 43,
            "niter" => 44,
            "oil" => 45,
            "uranium" => 46,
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
