use std::{collections::BTreeSet, ops::RangeInclusive};

use crate::{
    geography::NaturalWonderMap,
    hex::{Board, Hex, HexGeometry},
    ids::PlotId,
    model::{Feature, Plot},
    query::is_passable_land,
    rng::Rng,
};

const PLOTS_PER_VILLAGE: usize = 128;

/// Place villages in stock setter order using the map stream after starting plots are registered.
pub(super) fn place(
    board: &Board,
    wonders: &NaturalWonderMap,
    volcanoes: &[PlotId],
    registered_starts: &[PlotId],
    rng: &mut Rng,
) -> Vec<PlotId> {
    let geometry = board.geometry();
    let starts: BTreeSet<_> = registered_starts.iter().copied().collect();
    let mut placed = BTreeSet::new();
    let mut villages = Vec::new();
    let column_major =
        (0..board.width).flat_map(|x| (0..board.height).map(move |y| PlotId(y * board.width + x)));

    for (visited, plot) in column_major.enumerate() {
        if !placed.is_empty() && visited <= PLOTS_PER_VILLAGE * placed.len() {
            continue;
        }
        if is_eligible_land(board.get(plot).unwrap())
            && !volcanoes.contains(&plot)
            && wonders.at(plot).is_none()
            && !stencil_contains(geometry, plot, -3..=2, 3, &placed)
            && !stencil_contains(geometry, plot, -3..=3, 4, &starts)
            && rng.native_below(2) == 1
        {
            placed.insert(plot);
            villages.push(plot);
        }
    }
    villages
}

fn is_eligible_land(plot: &Plot) -> bool {
    is_passable_land(plot)
        && plot.improvement.is_none()
        && plot.resource.is_none()
        && plot.city.is_none()
        && plot.wonder.is_none()
        && matches!(
            plot.feature,
            None | Some(
                Feature::Woods | Feature::Rainforest | Feature::Marsh | Feature::Floodplains
            )
        )
}

fn stencil_contains(
    geometry: HexGeometry,
    plot: PlotId,
    offsets: RangeInclusive<i32>,
    radius: u32,
    candidates: &BTreeSet<PlotId>,
) -> bool {
    if candidates.is_empty() {
        return false;
    }
    let center = geometry.hex(plot).unwrap();
    // Stock clips each axial offset separately before checking wrapped hex distance.
    offsets.clone().any(|dq| {
        offsets.clone().any(|dr| {
            geometry
                .id_at(Hex {
                    q: center.q + dq,
                    r: center.r + dr,
                })
                .is_some_and(|neighbor| {
                    candidates.contains(&neighbor)
                        && geometry.distance(plot, neighbor).unwrap() <= radius
                })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geography::{WonderId, WonderInstance};
    use crate::model::ImprovementKind;
    use crate::model::ResourceKind;
    use crate::{
        geography::NaturalWonder,
        ids::CityId,
        model::{Improvement, Terrain},
    };
    use std::collections::BTreeMap;

    fn sparse_board(width: u32, height: u32, land: &[PlotId]) -> Board {
        let mut board = Board::new(
            width,
            height,
            false,
            Plot {
                terrain: Terrain::Ocean,
                ..Plot::default()
            },
        );
        for &plot in land {
            board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
        }
        board
    }

    #[test]
    fn eligible_terrain_and_live_features() {
        for terrain in [
            Terrain::Grassland,
            Terrain::Plains,
            Terrain::Desert,
            Terrain::Tundra,
            Terrain::Snow,
        ] {
            for hills in [true, false] {
                assert!(is_eligible_land(&Plot {
                    terrain,
                    hills,
                    ..Plot::default()
                }));
            }
        }
        for terrain in [Terrain::Coast, Terrain::Ocean, Terrain::Mountain] {
            assert!(!is_eligible_land(&Plot {
                terrain,
                ..Plot::default()
            }));
        }
        for feature in [
            Feature::Woods,
            Feature::Rainforest,
            Feature::Marsh,
            Feature::Floodplains,
        ] {
            assert!(is_eligible_land(&Plot {
                feature: Some(feature),
                ..Plot::default()
            }));
        }
        for feature in [
            Feature::Reef,
            Feature::Oasis,
            Feature::Geothermal,
            Feature::BurningWoods,
            Feature::BurningRainforest,
            Feature::BurntWoods,
            Feature::BurntRainforest,
            Feature::Ice,
        ] {
            assert!(!is_eligible_land(&Plot {
                feature: Some(feature),
                ..Plot::default()
            }));
        }
    }

    #[test]
    fn occupied_plots_volcanoes_and_natural_wonder_tiles_consume_no_draw() {
        let mut board = Board::new(8, 1, false, Plot::default());
        board.plots[0].city = Some(CityId(0));
        board.plots[1].improvement = Some(Improvement {
            kind: ImprovementKind::Farm,
            pillaged: false,
        });
        board.plots[2].resource = Some(ResourceKind::Wheat);
        board.plots[3].wonder = Some(crate::model::WonderKind::Pyramids);
        let wonders = BTreeMap::from([(
            WonderId(0),
            WonderInstance {
                kind: NaturalWonder::ChocolateHills,
                tiles: BTreeSet::from([PlotId(4), PlotId(5)]).into(),
            },
        )])
        .into();
        let mut rng = Rng::stock_gameplay(0x3039);
        assert_eq!(
            place(&board, &wonders, &[PlotId(6)], &[], &mut rng),
            [PlotId(7)]
        );
        assert_eq!(rng.state, 0xd3dc167e);
    }

    #[test]
    fn scan_visits_columns_first_and_draws_again_after_a_failed_coin_flip() {
        let board = sparse_board(2, 2, &[PlotId(0), PlotId(1), PlotId(2)]);
        let mut rng = Rng::stock_gameplay(0);
        assert_eq!(
            place(&board, &NaturalWonderMap::default(), &[], &[], &mut rng),
            [PlotId(2)]
        );
        assert_eq!(rng.state, 0xd3dc167e);
    }

    #[test]
    fn density_counts_ineligible_plots_and_uses_a_strict_threshold() {
        // The land plots have scan positions 0, 128, 129, 256 and 257.
        let board = sparse_board(
            3,
            100,
            &[PlotId(0), PlotId(85), PlotId(88), PlotId(170), PlotId(173)],
        );
        let mut rng = Rng::stock_gameplay(0x3039);
        assert_eq!(
            place(&board, &NaturalWonderMap::default(), &[], &[], &mut rng),
            [PlotId(0), PlotId(88), PlotId(173)]
        );
        assert_eq!(rng.state, 0xd6651c2c);
    }

    #[test]
    fn axial_stencils_clip_both_offsets_and_check_hex_distance() {
        let geometry = HexGeometry::new(16, 16, false).unwrap();
        let center = Hex { q: 4, r: 8 };
        let plot = geometry.id_at(center).unwrap();
        let contains = |dq, dr, offsets, radius| {
            let neighbor = geometry
                .id_at(Hex {
                    q: center.q + dq,
                    r: center.r + dr,
                })
                .unwrap();
            stencil_contains(geometry, plot, offsets, radius, &BTreeSet::from([neighbor]))
        };

        assert!(contains(-3, 0, -3..=2, 3));
        assert!(contains(0, -3, -3..=2, 3));
        assert!(!contains(3, 0, -3..=2, 3));
        assert!(!contains(0, 3, -3..=2, 3));
        assert!(!contains(-3, -1, -3..=2, 3));
        assert!(contains(3, 1, -3..=3, 4));
        assert!(!contains(3, 2, -3..=3, 4));
        assert!(!contains(4, 0, -3..=3, 4));
        assert!(!contains(0, 4, -3..=3, 4));
    }

    #[test]
    fn registered_starts_and_new_villages_block_across_the_wrap_seam() {
        let left = PlotId(36);
        let right = PlotId(47);
        let far = PlotId(611);
        let mut board = sparse_board(12, 64, &[left, right, far]);
        let mut rng = Rng::stock_gameplay(0x3039);
        board.wrap_x = true;
        // The new village on the first column blocks the last column after density admits it.
        assert_eq!(
            place(&board, &NaturalWonderMap::default(), &[], &[], &mut rng),
            [left, far]
        );
        assert_eq!(rng.state, 0xa70427df);

        let mut rng = Rng::stock_gameplay(0x3039);
        assert_eq!(
            place(
                &board,
                &NaturalWonderMap::default(),
                &[],
                &[right],
                &mut rng
            ),
            [far]
        );
        assert_eq!(rng.state, 0xd3dc167e);
    }
}
