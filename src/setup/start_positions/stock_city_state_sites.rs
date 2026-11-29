use super::{
    deposit,
    stock_candidates::{StockMajorStartCandidates, axial_scan},
    stock_regions::StockStartRegions,
};
use crate::{
    geography::NaturalWonderMap,
    hex::{Board, HexGeometry},
    ids::PlotId,
    model::{Feature, Terrain},
    query::is_water,
    rules::{ResourceClass, Ruleset},
    setup::placement_rank::{Ranked, rank},
};

const MAJOR_BUFFER: u32 = 6;
const CITY_STATE_BUFFER: u32 = 5;

/// Select Ancient Era City-State sites on Standard Continents in region order.
pub(super) fn select_sites(
    board: &mut Board,
    rules: &Ruleset,
    wonders: &NaturalWonderMap,
    regions: &StockStartRegions,
    selected_major_sites: &[PlotId],
    registered_major_starts: &[PlotId],
    requested: usize,
) -> Vec<PlotId> {
    if requested == 0 {
        return Vec::new();
    }

    let mut registered = registered_major_starts.to_vec();
    registered.sort_unstable();
    let geometry = board.geometry();
    let candidates = StockMajorStartCandidates {
        board,
        rules,
        wonders,
    };
    let fertility: Vec<_> = board
        .ids()
        .map(|plot| candidates.fertility(plot, None).unwrap())
        .collect();
    let city_state_regions = regions.city_state_regions(
        &fertility,
        |plot| {
            let percent = 100 - proximity_penalty(geometry, plot, &registered);
            (u64::from(fertility[plot.0 as usize]) * u64::from(percent) / 100) as u32
        },
        requested,
    );

    let mut starts = Vec::with_capacity(requested.min(city_state_regions.len()));
    for region in city_state_regions {
        let candidates = StockMajorStartCandidates {
            board,
            rules,
            wonders,
        };
        let Some((site, grade)) = choose_region_site(
            &candidates,
            regions.plots_in_region(region),
            selected_major_sites,
            &starts,
        ) else {
            continue;
        };
        if grade == Grade::Full {
            let tile = board.get_mut(site).unwrap();
            if deposit(rules, tile).is_some_and(|def| def.class == ResourceClass::Bonus) {
                tile.resource = None;
            }
        }
        starts.push(site);
        if starts.len() == requested {
            break;
        }
    }
    starts
}

fn proximity_penalty(geometry: HexGeometry, plot: PlotId, registered: &[PlotId]) -> u32 {
    let mut radius = MAJOR_BUFFER;
    let mut penalty = 0;
    for &start in registered {
        radius /= 2;
        let Some(distance) = geometry.distance(plot, start) else {
            continue;
        };
        let percent = match distance.checked_sub(radius) {
            None => return 100,
            Some(0) => 75,
            Some(1) => 50,
            Some(2) => 25,
            _ => 0,
        };
        penalty = penalty.max(percent);
    }
    penalty
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Grade {
    Unchecked,
    Passable,
    Land,
    MajorSpacing,
    CityStateSpacing,
    Ring,
    WonderBuffer,
    CenterResource,
    Full,
}

fn choose_region_site(
    candidates: &StockMajorStartCandidates<'_>,
    plots: impl Iterator<Item = PlotId>,
    major_sites: &[PlotId],
    city_state_sites: &[PlotId],
) -> Option<(PlotId, Grade)> {
    let mut ranked: Vec<_> = plots
        .map(|value| Ranked {
            value,
            score: candidates.fertility(value, None).unwrap(),
        })
        .collect();
    rank(&mut ranked);

    let mut best = (ranked.first()?.value, Grade::Unchecked);
    for entry in ranked {
        let grade = grade(candidates, entry.value, major_sites, city_state_sites);
        if grade == Grade::Full {
            return Some((entry.value, grade));
        }
        if grade > best.1 {
            best = (entry.value, grade);
        }
    }
    Some(best)
}

fn grade(
    candidates: &StockMajorStartCandidates<'_>,
    plot: PlotId,
    major_sites: &[PlotId],
    city_state_sites: &[PlotId],
) -> Grade {
    let board = candidates.board;
    let tile = board.get(plot).unwrap();
    if !candidates.passable(plot, tile) {
        return Grade::Unchecked;
    }
    if is_water(tile) {
        return Grade::Passable;
    }
    if within_buffer(board, plot, major_sites, MAJOR_BUFFER) {
        return Grade::Land;
    }
    if within_buffer(board, plot, city_state_sites, CITY_STATE_BUFFER) {
        return Grade::MajorSpacing;
    }
    if !valid_ring(candidates, plot) {
        return Grade::CityStateSpacing;
    }
    if axial_scan(board.geometry(), board.hex(plot).unwrap(), 3)
        .any(|id| candidates.wonder(id).is_some())
    {
        return Grade::Ring;
    }
    if tile.resource.is_some()
        && !deposit(candidates.rules, tile).is_some_and(|def| def.class == ResourceClass::Bonus)
    {
        return Grade::WonderBuffer;
    }
    if tile.feature == Some(Feature::Oasis) {
        return Grade::CenterResource;
    }
    Grade::Full
}

fn within_buffer(board: &Board, plot: PlotId, sites: &[PlotId], distance: u32) -> bool {
    sites
        .iter()
        .any(|&site| board.distance(plot, site).is_some_and(|d| d <= distance))
}

fn valid_ring(candidates: &StockMajorStartCandidates<'_>, plot: PlotId) -> bool {
    let board = candidates.board;
    if plot.0 / board.width == 0 {
        return false;
    }
    let mut scratch = [PlotId(0); 6];
    let ring = board.neighbors_into(plot, &mut scratch);
    let (mut impassable, mut water) = (0, 0);
    let mut snow = usize::from(board.get(plot).unwrap().terrain == Terrain::Snow);
    for &id in ring {
        let neighbor = board.get(id).unwrap();
        impassable += usize::from(!candidates.passable(id, neighbor));
        water += usize::from(is_water(neighbor));
        snow += usize::from(neighbor.terrain == Terrain::Snow);
    }
    impassable < 4 && water < 5 && impassable + water < 6 && snow <= 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geography::{WonderId, WonderInstance};
    use crate::model::ResourceKind;
    use crate::{
        geography::{ContinentId, ContinentStamp, NaturalWonder},
        hex::Hex,
        model::Plot,
        setup::start_positions::stock_regions::major_regions,
    };

    fn board() -> Board {
        Board::new(34, 8, true, Plot::default())
    }

    fn at(board: &Board, x: u32, y: u32) -> PlotId {
        PlotId(y * board.width + x)
    }

    fn stamp(id: u32, plots: impl IntoIterator<Item = PlotId>) -> ContinentStamp {
        ContinentStamp {
            id: ContinentId(id),
            name: "",
            plots: plots.into_iter().collect(),
        }
    }

    #[test]
    fn proximity_uses_halved_radii_wrapping_and_the_maximum_penalty() {
        let board = board();
        let geometry = board.geometry();
        let registered = [2, 13, 25].map(|x| at(&board, x, 3));
        for (x, penalty) in [
            (4, 100),
            (5, 75),
            (6, 50),
            (7, 25),
            (8, 0),
            (13, 100),
            (14, 75),
            (15, 50),
            (16, 25),
            (17, 0),
            (25, 75),
            (26, 50),
            (27, 25),
            (28, 0),
            (33, 75),
        ] {
            assert_eq!(
                proximity_penalty(geometry, at(&board, x, 3), &registered),
                penalty,
                "column {x}"
            );
        }
        assert_eq!(
            proximity_penalty(
                geometry,
                at(&board, 6, 3),
                &[registered[0], at(&board, 8, 3)]
            ),
            50
        );
    }

    #[test]
    fn registered_starts_reorder_regions_without_blocking_candidate_sites() {
        let mut board = board();
        let rules = Ruleset::stock();
        let wonders = NaturalWonderMap::default();
        let rectangle = |west: u32, east: u32, south: u32, north: u32| {
            (south..=north)
                .flat_map(|y| (west..=east).map(move |x| PlotId(y * 34 + x)))
                .collect::<Vec<_>>()
        };
        let near = rectangle(3, 8, 1, 5);
        let far = rectangle(19, 22, 2, 5);
        let regions = major_regions(
            &StockMajorStartCandidates {
                board: &board,
                rules: &rules,
                wonders: &wonders,
            },
            &[stamp(0, near.clone()), stamp(1, far.clone())],
            0,
        );
        let registered = [at(&board, 30, 7), at(&board, 6, 3)];
        let unweighted = select_sites(&mut board, &rules, &wonders, &regions, &[], &[], 1);
        assert!(near.contains(&unweighted[0]));
        let sites = select_sites(&mut board, &rules, &wonders, &regions, &[], &registered, 1);
        assert!(far.contains(&sites[0]));
        let sites = select_sites(
            &mut board,
            &rules,
            &wonders,
            &regions,
            &[],
            &registered[..1],
            1,
        );
        assert_eq!(sites, unweighted);

        let only_near = major_regions(
            &StockMajorStartCandidates {
                board: &board,
                rules: &rules,
                wonders: &wonders,
            },
            &[stamp(0, near)],
            0,
        );
        assert_eq!(
            select_sites(
                &mut board,
                &rules,
                &wonders,
                &only_near,
                &[],
                &unweighted,
                1
            ),
            unweighted
        );

        let selected = [unweighted[0]];
        let candidates = StockMajorStartCandidates {
            board: &board,
            rules: &rules,
            wonders: &wonders,
        };
        assert_eq!(
            grade(&candidates, unweighted[0], &selected, &[]),
            Grade::Land
        );
        assert_eq!(grade(&candidates, unweighted[0], &[], &[]), Grade::Full);
    }

    #[test]
    fn gates_use_independent_counts_and_include_axial_wonder_corners() {
        let mut board = board();
        let rules = Ruleset::stock();
        let mut wonders = NaturalWonderMap::default();
        let center = at(&board, 13, 3);
        let ring = board.neighbors(center);
        let grade_on = |board: &Board, wonders: &NaturalWonderMap, plot| {
            grade(
                &StockMajorStartCandidates {
                    board,
                    rules: &rules,
                    wonders,
                },
                plot,
                &[],
                &[],
            )
        };

        assert_eq!(
            grade_on(&board, &wonders, at(&board, 13, 0)),
            Grade::CityStateSpacing
        );
        assert_eq!(grade_on(&board, &wonders, at(&board, 13, 7)), Grade::Full);
        for &id in &ring[..4] {
            board.get_mut(id).unwrap().terrain = Terrain::Coast;
        }
        for &id in &ring[..2] {
            board.get_mut(id).unwrap().feature = Some(Feature::Ice);
        }
        assert_eq!(grade_on(&board, &wonders, center), Grade::CityStateSpacing);
        board.get_mut(ring[1]).unwrap().feature = None;
        assert_eq!(grade_on(&board, &wonders, center), Grade::Full);
        board.get_mut(ring[4]).unwrap().terrain = Terrain::Coast;
        assert_eq!(grade_on(&board, &wonders, center), Grade::CityStateSpacing);
        for &id in &ring[..4] {
            let tile = board.get_mut(id).unwrap();
            tile.terrain = Terrain::Mountain;
            tile.feature = None;
        }
        board.get_mut(ring[4]).unwrap().terrain = Terrain::Grassland;
        assert_eq!(grade_on(&board, &wonders, center), Grade::CityStateSpacing);
        for &id in &[center, ring[0], ring[1]] {
            let tile = board.get_mut(id).unwrap();
            tile.terrain = Terrain::Snow;
            tile.hills = true;
        }
        assert_eq!(grade_on(&board, &wonders, center), Grade::CityStateSpacing);
        board.get_mut(ring[1]).unwrap().terrain = Terrain::Mountain;
        assert_eq!(grade_on(&board, &wonders, center), Grade::Full);

        let hex = board.hex(center).unwrap();
        let corner = board
            .id_at(Hex {
                q: hex.q + 3,
                r: hex.r + 3,
            })
            .unwrap();
        assert_eq!(board.distance(center, corner), Some(6));
        wonders.insert(
            WonderId(0),
            WonderInstance {
                kind: NaturalWonder::ChocolateHills,
                tiles: [corner].into(),
            },
        );
        assert_eq!(grade_on(&board, &wonders, center), Grade::Ring);
    }

    #[test]
    fn fallback_improves_gate_rank_and_keeps_sorted_ties() {
        let mut board = board();
        let rules = Ruleset::stock();
        let wonders = NaturalWonderMap::default();
        let [first, middle, last] = [4, 10, 16].map(|x| at(&board, x, 4));
        for plot in [first, middle, last] {
            board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
        }
        let select = |board: &Board, plots: &[PlotId]| {
            choose_region_site(
                &StockMajorStartCandidates {
                    board,
                    rules: &rules,
                    wonders: &wonders,
                },
                plots.iter().copied(),
                &[at(board, 22, 4)],
                &[at(board, 5, 4)],
            )
        };
        assert_eq!(select(&board, &[]), None);
        assert_eq!(
            select(&board, &[first, middle, last]),
            Some((middle, Grade::Unchecked))
        );

        for plot in [first, middle] {
            board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
        }
        let tile = board.get_mut(last).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.resource = Some(ResourceKind::Diamonds);
        assert_eq!(
            select(&board, &[first, middle, last]),
            Some((first, Grade::MajorSpacing))
        );

        let oasis = at(&board, 28, 4);
        let tile = board.get_mut(oasis).unwrap();
        tile.terrain = Terrain::Desert;
        tile.feature = Some(Feature::Oasis);
        assert_eq!(select(&board, &[oasis]), Some((oasis, Grade::Land)));
        assert_eq!(
            select(&board, &[at(&board, 29, 4)]),
            Some((at(&board, 29, 4), Grade::Full))
        );
    }

    #[test]
    fn empty_regions_do_not_fill_quota_or_trigger_a_map_retry() {
        let mut board = board();
        let rules = Ruleset::stock();
        let wonders = NaturalWonderMap::default();
        let plots: Vec<_> = (4..=8).map(|x| at(&board, x, 4)).collect();
        for &plot in &plots {
            board.get_mut(plot).unwrap().resource = Some(ResourceKind::Diamonds);
        }
        let regions = major_regions(
            &StockMajorStartCandidates {
                board: &board,
                rules: &rules,
                wonders: &wonders,
            },
            &[stamp(0, plots.clone())],
            0,
        );
        let sites = select_sites(&mut board, &rules, &wonders, &regions, &[], &plots[2..3], 2);
        assert_eq!(sites.len(), 1);
        assert!(plots.contains(&sites[0]));
    }

    #[test]
    fn clears_only_full_site_bonus_resources() {
        let mut board = board();
        let rules = Ruleset::stock();
        let wonders = NaturalWonderMap::default();
        let full: Vec<_> = (2..12).map(|x| at(&board, x, 7)).collect();
        let fallback: Vec<_> = (2..11).map(|x| at(&board, x, 0)).collect();
        for &plot in full.iter().chain(&fallback) {
            board.get_mut(plot).unwrap().resource = Some(ResourceKind::Wheat);
        }
        let regions = major_regions(
            &StockMajorStartCandidates {
                board: &board,
                rules: &rules,
                wonders: &wonders,
            },
            &[stamp(0, full.clone()), stamp(1, fallback.clone())],
            0,
        );
        assert!(select_sites(&mut board, &rules, &wonders, &regions, &[], &[], 0).is_empty());
        let sites = select_sites(&mut board, &rules, &wonders, &regions, &[], &[], 2);
        assert_eq!(sites.len(), 2);
        assert!(full.contains(&sites[0]));
        assert!(fallback.contains(&sites[1]));
        assert_eq!(board.get(sites[0]).unwrap().resource, None);
        assert_eq!(
            board.get(sites[1]).unwrap().resource,
            Some(ResourceKind::Wheat)
        );
    }
}
