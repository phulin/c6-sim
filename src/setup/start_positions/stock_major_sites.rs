use super::{
    StartPosition, deposit,
    stock_candidates::{CandidateGrade, FallbackGrade, RegionBounds, StockMajorStartCandidates},
    stock_regions::StockStartRegions,
};
use crate::model::ResourceKind;
use crate::{
    geography::{NaturalWonderMap, wonder_allows_generated_resource},
    hex::Board,
    ids::PlotId,
    model::{Feature, Plot, Terrain},
    query::is_passable_land,
    rng::Rng,
    rules::{ResourceClass, Ruleset},
    setup::placement_rank::{Ranked, rank},
};

// Native compass order starts at northeast.
const DIRECTIONS: [usize; 6] = [5, 0, 1, 2, 3, 4];
const PRODUCTION_BONUSES: [ResourceKind; 3] = [
    ResourceKind::Copper,
    ResourceKind::Deer,
    ResourceKind::Stone,
];

/// Select Ancient Era major sites in region visit order.
pub(super) fn select_major_sites(
    board: &mut Board,
    rules: &Ruleset,
    wonders: &NaturalWonderMap,
    regions: &StockStartRegions,
    requested_count: usize,
    require_luxury: bool,
    start_position: StartPosition,
    rng: &mut Rng,
) -> Vec<PlotId> {
    let visits = regions.majors.iter().copied().take(requested_count).rev();
    let mut starts = Vec::with_capacity(visits.len());
    for region in visits {
        let candidates = StockMajorStartCandidates {
            board,
            rules,
            wonders,
        };
        let Some((site, grade)) = choose_region_site(
            &candidates,
            regions.plots_in_region(region),
            region.bounds,
            &starts,
            require_luxury,
            start_position,
        ) else {
            continue;
        };
        if grade == CandidateGrade::Full {
            // Starts are designated later, after bias assignment.
            adjust_full_site(board, rules, wonders, site, &[], rng);
        }
        starts.push(site);
    }
    starts
}

fn choose_region_site(
    candidates: &StockMajorStartCandidates<'_>,
    plots: impl IntoIterator<Item = PlotId>,
    bounds: RegionBounds,
    prior_majors: &[PlotId],
    require_luxury: bool,
    start_position: StartPosition,
) -> Option<(PlotId, CandidateGrade)> {
    let mut ranked: Vec<_> = plots
        .into_iter()
        .filter_map(|value| {
            let score = candidates.fertility(value, Some(bounds))?;
            Some(Ranked { value, score })
        })
        .collect();
    rank(&mut ranked);

    let mut fallback = (ranked.first()?.value, FallbackGrade::Unchecked);
    for entry in ranked {
        match candidates.grade(entry.value, prior_majors, require_luxury, start_position)? {
            CandidateGrade::Full => return Some((entry.value, CandidateGrade::Full)),
            CandidateGrade::Fallback(grade) if grade > fallback.1 => {
                fallback = (entry.value, grade);
            }
            CandidateGrade::Fallback(_) => {}
        }
    }
    Some((fallback.0, CandidateGrade::Fallback(fallback.1)))
}

fn adjust_full_site(
    board: &mut Board,
    rules: &Ruleset,
    wonders: &NaturalWonderMap,
    site: PlotId,
    designated_starts: &[PlotId],
    rng: &mut Rng,
) {
    let center = board.get_mut(site).unwrap();
    if deposit(rules, center).is_some_and(|resource| resource.class == ResourceClass::Bonus) {
        center.resource = None;
    }

    let candidates = StockMajorStartCandidates {
        board,
        rules,
        wonders,
    };
    let mut ring = [PlotId(0); 6];
    let (mut food, mut production, mut max_food, mut max_production) = (0, 0, 0, 0);
    for &plot in board.neighbors_into(site, &mut ring) {
        let yields = candidates.omniscient_yields(plot).unwrap();
        let tile_food = yields.food / 100;
        let tile_production = yields.production / 100;
        food += tile_food;
        production += tile_production;
        max_food = max_food.max(tile_food);
        max_production = max_production.max(tile_production);
    }

    if food < 7 || max_food < 3 {
        // The stock food lookup compares incompatible resource identifiers and finds no matches.
        rng.native_below(6);
    }
    if production < 5 || max_production < 2 {
        add_production_bonus(board, wonders, site, designated_starts, rng);
    }
}

fn add_production_bonus(
    board: &mut Board,
    wonders: &NaturalWonderMap,
    site: PlotId,
    designated_starts: &[PlotId],
    rng: &mut Rng,
) {
    let first = rng.native_below(6) as usize;
    let center = board.hex(site).unwrap();
    for offset in 0..6 {
        let direction = DIRECTIONS[(first + offset) % 6];
        let Some(plot) = board
            .id_at(center.neighbor(direction))
            .filter(|&plot| plot != site)
        else {
            continue;
        };

        // Each on-map neighbor consumes a complete fresh shuffle, even when occupied.
        let mut available = PRODUCTION_BONUSES;
        let shuffled: [ResourceKind; 3] = std::array::from_fn(|position| {
            let remaining = available.len() - position;
            let picked = rng.native_below(remaining as u16) as usize;
            let resource = available[picked];
            available.copy_within(picked + 1..remaining, picked);
            resource
        });
        let tile = board.get(plot).unwrap();
        if tile.resource.is_some()
            || tile.city.is_some()
            || tile.wonder.is_some()
            || designated_starts.contains(&plot)
            || !wonder_allows_generated_resource(wonders, board, plot)
        {
            continue;
        }
        if let Some(resource) = shuffled
            .into_iter()
            .find(|&resource| accepts(resource, tile))
        {
            board.get_mut(plot).unwrap().resource = Some(resource);
            return;
        }
    }
}

fn accepts(resource: ResourceKind, tile: &Plot) -> bool {
    match (resource, tile.feature) {
        (ResourceKind::Deer, Some(Feature::Woods)) => true,
        (ResourceKind::Deer, None) => tile.terrain == Terrain::Tundra,
        (ResourceKind::Stone, None) => tile.terrain == Terrain::Grassland,
        (ResourceKind::Copper, None) => tile.hills && is_passable_land(tile),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geography::{WonderId, WonderInstance};
    use crate::{
        geography::{ContinentId, ContinentStamp, NaturalWonder},
        model::MapSize,
        setup::{
            GameConfig, MapProfile, Rainfall, Resources,
            map_profiles::generate_stock_map_with_resources,
            start_positions::{
                StartPreference, choose_stock_duel_land_starts,
                stock_regions::{
                    PANGAEA_MAJOR_FERTILITY, major_regions, major_regions_with_minimum,
                },
            },
        },
    };
    use std::collections::BTreeMap;

    fn at(board: &Board, x: u32, y: u32) -> PlotId {
        PlotId(y * board.width + x)
    }

    fn ring(board: &Board, site: PlotId) -> [PlotId; 6] {
        let center = board.hex(site).unwrap();
        DIRECTIONS.map(|direction| board.id_at(center.neighbor(direction)).unwrap())
    }

    fn stamp(board: &Board, id: u32, columns: std::ops::RangeInclusive<u32>) -> ContinentStamp {
        ContinentStamp {
            id: ContinentId(id),
            name: "",
            plots: (6..=14)
                .flat_map(|y| columns.clone().map(move |x| at(board, x, y)))
                .collect(),
        }
    }

    #[test]
    fn balanced_duel_selects_sites_and_adjusts_common_resources_before_bias() {
        let config = GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            width: 44,
            height: 26,
            seed: 591_941,
            map_seed: Some(917_431),
            start_position: StartPosition::Balanced,
            major_players: 2,
            city_states: 0,
            ..GameConfig::default()
        };
        let rules = Ruleset::stock();
        let mut board = Board::new(config.width, config.height, true, Plot::default());
        let mut rng = Rng::stock_gameplay(config.map_seed.unwrap());
        let (map, placed) =
            generate_stock_map_with_resources(&mut board, &config, None, &mut rng).unwrap();
        assert!(placed);
        assert_eq!(rng.state, 0x423c8e4e);
        let wonders = map.geography.unwrap().natural_wonders.unwrap();
        let regions = major_regions_with_minimum(
            &StockMajorStartCandidates {
                board: &board,
                rules: &rules,
                wonders: &wonders,
            },
            &map.continent_stamps,
            2,
            PANGAEA_MAJOR_FERTILITY,
        );
        let sites = select_major_sites(
            &mut board,
            &rules,
            &wonders,
            &regions,
            2,
            true,
            StartPosition::Balanced,
            &mut rng,
        );
        assert_eq!(sites, [PlotId(732), PlotId(502)]);
        assert_eq!(rng.state, 0x586a0868);
        assert_eq!(board.get(PlotId(732)).unwrap().resource, None);
        assert_eq!(board.get(PlotId(502)).unwrap().resource, None);
        assert_eq!(
            board.get(PlotId(459)).unwrap().resource,
            Some(ResourceKind::Copper)
        );
    }

    #[test]
    fn wet_duel_stock_resources_through_major_site_selection() {
        // America and Japan each contribute one land major. Bias assignment comes later.
        let config = GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            width: 44,
            height: 26,
            seed: 591_945,
            map_seed: Some(917_431),
            rainfall: Rainfall::Wet,
            resources: Resources::Standard,
            start_position: StartPosition::Standard,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        };
        let rules = crate::content::stock_ruleset();
        let mut board = Board::new(config.width, config.height, true, Plot::default());
        let seed = config.map_seed.unwrap();
        let mut map_rand = Rng::stock_gameplay(seed);
        let (map, stock_resources) =
            generate_stock_map_with_resources(&mut board, &config, None, &mut map_rand).unwrap();
        assert!(stock_resources);

        let mut expected_rng = Rng::stock_gameplay(seed);
        for _ in 0..345_814 {
            expected_rng.next_u64();
        }
        assert_eq!(map_rand, expected_rng, "resource handoff draw 345814");
        assert_eq!(map_rand.state, 0x3b2f5739);

        let [continent] = map.continent_stamps.as_slice() else {
            panic!("expected one stamped continent");
        };
        assert_eq!((continent.id, continent.name), (ContinentId(27), "Nena"));
        let wonders = map.geography.unwrap().natural_wonders.unwrap();
        let candidates = StockMajorStartCandidates {
            board: &board,
            rules: &rules,
            wonders: &wonders,
        };
        assert_eq!(PANGAEA_MAJOR_FERTILITY, 300);
        // A single seat keeps the eligible landmass whole so its totals can be checked.
        let undivided = major_regions_with_minimum(
            &candidates,
            &map.continent_stamps,
            1,
            PANGAEA_MAJOR_FERTILITY,
        );
        assert!(undivided.minor_only.is_empty());
        let [whole] = undivided.majors.as_slice() else {
            panic!("expected one eligible landmass");
        };
        assert_eq!(whole.fertility, 2609);
        assert_eq!(undivided.plots_in_region(*whole).count(), 442);

        let regions = major_regions_with_minimum(
            &candidates,
            &map.continent_stamps,
            config.major_players as usize,
            PANGAEA_MAJOR_FERTILITY,
        );
        assert!(regions.minor_only.is_empty());
        let [west, east] = regions.majors.as_slice() else {
            panic!("expected two major start regions");
        };
        for (&region, expected) in [
            (west, (25, 0, 19, 5, 1349, 242)),
            (east, (25, 0, 43, 20, 1260, 200)),
        ] {
            let RegionBounds {
                north,
                south,
                east,
                west,
                ..
            } = region.bounds;
            assert_eq!(
                (
                    north,
                    south,
                    east,
                    west,
                    region.fertility,
                    regions.plots_in_region(region).count()
                ),
                expected,
            );
        }

        let eastern_site = PlotId(741);
        let western_site = PlotId(677);
        let mut rejected_board = board.clone();
        let mut rejected_rng = map_rand.clone();
        assert!(
            choose_stock_duel_land_starts(
                &mut rejected_board,
                &rules,
                &wonders,
                &map.continent_stamps,
                &[
                    StartPreference {
                        opening_plots: 20,
                        ..Default::default()
                    },
                    StartPreference::default(),
                ],
                StartPosition::Standard,
                &mut rejected_rng,
            )
            .is_none()
        );
        assert_eq!(rejected_board.plots, board.plots);
        assert_eq!(rejected_rng, map_rand);

        let require_luxury = true;
        for (&region, prior, site) in [
            (east, [].as_slice(), eastern_site),
            (west, [eastern_site].as_slice(), western_site),
        ] {
            assert_eq!(
                choose_region_site(
                    &candidates,
                    regions.plots_in_region(region),
                    region.bounds,
                    prior,
                    require_luxury,
                    StartPosition::Standard,
                ),
                Some((site, CandidateGrade::Full)),
            );
        }

        // The eastern site draws a Food direction without changing any deposit.
        let mut east_only = board.clone();
        let mut east_rng = map_rand.clone();
        adjust_full_site(
            &mut east_only,
            &rules,
            &wonders,
            eastern_site,
            &[],
            &mut east_rng,
        );
        expected_rng.next_u64();
        assert_eq!(east_rng, expected_rng);
        for plot in board.ids() {
            assert_eq!(
                east_only.get(plot),
                board.get(plot),
                "eastern adjustment at {plot:?}"
            );
        }

        let mut expected_board = board.clone();
        let bananas = &mut expected_board.get_mut(western_site).unwrap().resource;
        assert_eq!(bananas.take(), Some(ResourceKind::Bananas));
        let stone = &mut expected_board.get_mut(PlotId(721)).unwrap().resource;
        assert_eq!(stone.replace(ResourceKind::Stone), None);

        assert_eq!(
            select_major_sites(
                &mut board,
                &rules,
                &wonders,
                &regions,
                config.major_players as usize,
                require_luxury,
                StartPosition::Standard,
                &mut map_rand
            ),
            [eastern_site, western_site],
        );
        for plot in board.ids() {
            assert_eq!(
                board.get(plot),
                expected_board.get(plot),
                "site adjustments at {plot:?}"
            );
        }
        for _ in 345_815..345_819 {
            expected_rng.next_u64();
        }
        assert_eq!(map_rand, expected_rng, "site selection exit draw 345819");
        assert_eq!(map_rand.state, 0xa653678a);

        let deposits = || {
            board
                .ids()
                .filter_map(|plot| Some((plot, board.get(plot)?.resource.as_ref()?)))
        };
        assert_eq!(deposits().count(), 155);
        let deposit_hash = deposits()
            .flat_map(|(plot, kind)| {
                plot.0
                    .to_le_bytes()
                    .into_iter()
                    .chain(b"RESOURCE_".iter().copied())
                    .chain(kind.as_str().bytes().map(|byte| byte.to_ascii_uppercase()))
                    .chain([0])
            })
            .fold(0xcbf29ce484222325u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            });
        assert_eq!(deposit_hash, 0x0fb62b18ed18c347);
    }

    #[test]
    fn ranked_fallback_ties_keep_the_first_and_any_full_site_wins() {
        let mut board = Board::new(30, 30, false, Plot::default());
        let plots = [at(&board, 10, 10), at(&board, 10, 11), at(&board, 10, 12)];
        let bounds = RegionBounds {
            west: 0,
            east: 20,
            south: 0,
            north: 20,
            chopped: Default::default(),
        };
        let rules = Ruleset::stock();
        let wonders = NaturalWonderMap::default();
        let select = |board: &Board| {
            choose_region_site(
                &StockMajorStartCandidates {
                    board,
                    rules: &rules,
                    wonders: &wonders,
                },
                plots,
                bounds,
                &[],
                false,
                StartPosition::Standard,
            )
        };

        // The stock sort moves the middle member of this tied triple to the front.
        for id in plots {
            board.get_mut(id).unwrap().terrain = Terrain::Mountain;
        }
        assert_eq!(
            select(&board),
            Some((plots[1], CandidateGrade::Fallback(FallbackGrade::Unchecked)))
        );
        board.get_mut(plots[0]).unwrap().terrain = Terrain::Coast;
        assert_eq!(
            select(&board),
            Some((plots[0], CandidateGrade::Fallback(FallbackGrade::Passable)))
        );
        board.get_mut(plots[0]).unwrap().terrain = Terrain::Mountain;
        board.get_mut(plots[1]).unwrap().terrain = Terrain::Grassland;
        assert_eq!(
            select(&board),
            Some((plots[1], CandidateGrade::Fallback(FallbackGrade::Separated)))
        );

        board.get_mut(plots[2]).unwrap().terrain = Terrain::Tundra;
        // Only the Tundra candidate touches freshwater. A more fertile luxury fallback comes first.
        let east = ring(&board, plots[2])[1];
        assert!(board.set_river(plots[2], east, true));
        board.get_mut(plots[1]).unwrap().resource = Some(ResourceKind::Diamonds);
        assert_eq!(select(&board), Some((plots[2], CandidateGrade::Full)));
    }

    #[test]
    fn descending_region_visits_pass_fallbacks_to_spacing_without_adjustment() {
        let mut board = Board::new(23, 22, false, Plot::default());
        let rules = Ruleset::stock();
        let wonders = NaturalWonderMap::default();
        let western_center = at(&board, 8, 10);
        let eastern_center = at(&board, 12, 10);
        board.get_mut(western_center).unwrap().resource = Some(ResourceKind::Rice);
        board.get_mut(eastern_center).unwrap().resource = Some(ResourceKind::Diamonds);
        let west_of_center = at(&board, 7, 10);
        assert!(board.set_river(western_center, west_of_center, true));

        let regions = major_regions(
            &StockMajorStartCandidates {
                board: &board,
                rules: &rules,
                wonders: &wonders,
            },
            &[stamp(&board, 0, 5..=11), stamp(&board, 1, 12..=17)],
            2,
        );
        assert_eq!(regions.majors.len(), 2);
        assert_eq!(regions.majors[1].bounds.west, 12);
        let mut rng = Rng::stock_gameplay(0);
        let initial_rng = rng.clone();
        assert_eq!(
            select_major_sites(
                &mut board,
                &rules,
                &wonders,
                &regions,
                2,
                false,
                StartPosition::Standard,
                &mut rng
            ),
            [eastern_center, western_center],
        );
        assert_eq!(rng, initial_rng);
        assert_eq!(
            board.get(western_center).unwrap().resource,
            Some(ResourceKind::Rice)
        );

        // With only the first region requested, the same western plot passes admission.
        assert_eq!(
            select_major_sites(
                &mut board,
                &rules,
                &wonders,
                &regions,
                1,
                false,
                StartPosition::Standard,
                &mut rng
            ),
            [western_center],
        );
        assert_eq!(board.get(western_center).unwrap().resource, None);
        assert_ne!(rng, initial_rng);
    }

    #[test]
    fn a_bonus_placed_in_another_region_changes_its_candidate_ranking() {
        let mut board = Board::new(23, 22, false, Plot::default());
        let rules = Ruleset::stock();
        let wonders = NaturalWonderMap::default();
        let eastern_site = at(&board, 12, 10);
        let western_center = at(&board, 8, 10);
        let western_neighbor = at(&board, 11, 10);
        board.get_mut(eastern_site).unwrap().resource = Some(ResourceKind::Rice);
        let east = at(&board, 13, 10);
        assert!(board.set_river(eastern_site, east, true));

        let candidates = StockMajorStartCandidates {
            board: &board,
            rules: &rules,
            wonders: &wonders,
        };
        let regions = major_regions(
            &candidates,
            &[stamp(&board, 0, 5..=11), stamp(&board, 1, 12..=17)],
            2,
        );
        let western_region = regions.majors[0];
        assert_eq!(
            choose_region_site(
                &candidates,
                regions.plots_in_region(western_region),
                western_region.bounds,
                &[eastern_site],
                false,
                StartPosition::Standard,
            ),
            Some((
                western_center,
                CandidateGrade::Fallback(FallbackGrade::Land)
            )),
        );

        let mut rng = Rng::stock_gameplay(0);
        assert_eq!(
            select_major_sites(
                &mut board,
                &rules,
                &wonders,
                &regions,
                2,
                false,
                StartPosition::Standard,
                &mut rng
            ),
            [eastern_site, western_neighbor],
        );
        assert_eq!(board.get(eastern_site).unwrap().resource, None);
        assert_eq!(
            board.get(western_neighbor).unwrap().resource,
            Some(ResourceKind::Stone)
        );
    }

    #[test]
    fn inclusive_thresholds_use_whole_omniscient_neighbor_yields() {
        let mut board = Board::new(9, 9, false, Plot::default());
        let site = at(&board, 4, 4);
        let [ne, east, se, sw, west, nw] = ring(&board, site);
        board.get_mut(site).unwrap().resource = Some(ResourceKind::Rice);
        board.get_mut(ne).unwrap().resource = Some(ResourceKind::Rice);
        *board.get_mut(east).unwrap() = Plot {
            terrain: Terrain::Plains,
            hills: true,
            ..Plot::default()
        };
        board.get_mut(se).unwrap().terrain = Terrain::Coast;
        *board.get_mut(sw).unwrap() = Plot {
            terrain: Terrain::Plains,
            feature: Some(Feature::Woods),
            ..Plot::default()
        };
        board.get_mut(west).unwrap().terrain = Terrain::Plains;
        *board.get_mut(nw).unwrap() = Plot {
            terrain: Terrain::Mountain,
            hills: true,
            ..Plot::default()
        };
        let mut rng = Rng::stock_gameplay(0);
        let mut expected = rng.clone();
        let rules = Ruleset::stock();
        let wonders = NaturalWonderMap::default();

        // Exactly seven Food, five Production, and the minimum single-plot maxima.
        adjust_full_site(&mut board, &rules, &wonders, site, &[], &mut rng);
        assert_eq!(board.get(site).unwrap().resource, None);
        assert_eq!(rng, expected);

        // Seven Food still, but no individual tile reaches three. Food consumes one draw.
        board.get_mut(ne).unwrap().resource = None;
        board.get_mut(se).unwrap().feature = Some(Feature::Reef);
        expected.native_below(6);
        adjust_full_site(&mut board, &rules, &wonders, site, &[], &mut rng);
        assert_eq!(rng, expected);
        assert!(board.plots.iter().all(|tile| tile.resource.is_none()));

        // Four Production qualifies despite the Mountain's Hills and the two
        // productive Plains. The restored seven Food does not spend a draw.
        board.get_mut(ne).unwrap().resource = Some(ResourceKind::Rice);
        board.get_mut(se).unwrap().feature = None;
        board.get_mut(west).unwrap().terrain = Terrain::Tundra;
        assert_eq!(expected.native_below(6), 4);
        for bound in [3, 2, 1] {
            expected.native_below(bound);
        }
        adjust_full_site(&mut board, &rules, &wonders, site, &[], &mut rng);
        assert_eq!(rng, expected);
        assert_eq!(board.get(west).unwrap().resource, Some(ResourceKind::Deer));
    }

    #[test]
    fn occupied_first_neighbor_shuffles_and_the_next_places_one_bonus() {
        let mut board = Board::new(9, 9, false, Plot::default());
        let site = at(&board, 4, 4);
        let [_, _, _, _, west, nw] = ring(&board, site);
        board.get_mut(site).unwrap().resource = Some(ResourceKind::Stone);
        let occupied = board.get_mut(west).unwrap();
        occupied.resource = Some(ResourceKind::Copper);
        occupied.hills = true;
        board.get_mut(nw).unwrap().hills = true;
        let mut rng = Rng::stock_gameplay(0);
        let mut expected = rng.clone();
        assert_eq!(expected.native_below(6), 0); // Food direction.
        assert_eq!(expected.native_below(6), 4); // Production starts at west.
        for bound in [3, 2, 1] {
            expected.native_below(bound);
        }
        assert_eq!(expected.native_below(3), 2); // Stone leads northwest's fresh shuffle.
        expected.native_below(2);
        expected.native_below(1);

        adjust_full_site(
            &mut board,
            &Ruleset::stock(),
            &NaturalWonderMap::default(),
            site,
            &[],
            &mut rng,
        );
        assert_eq!(rng, expected);
        let deposits: Vec<_> = board
            .ids()
            .filter_map(|plot| Some((plot, board.get(plot)?.resource?)))
            .collect();
        assert_eq!(
            deposits,
            [(west, ResourceKind::Copper), (nw, ResourceKind::Stone)]
        );
    }

    #[test]
    fn production_exhausts_only_on_map_neighbors_and_respects_live_gates() {
        let mut board = Board::new(8, 8, false, Plot::default());
        let site = at(&board, 4, 0);
        let center = board.hex(site).unwrap();
        let [ne, east, west, nw] = [0, 1, 4, 5]
            .map(|direction| board.id_at(center.neighbor(DIRECTIONS[direction])).unwrap());
        // Both northern plots are off the board. Of the remaining candidates, one is
        // in a city, one is designated, and Torres del Paine rules out the last two.
        board.get_mut(west).unwrap().city = Some(crate::ids::CityId(0));
        let wonders = BTreeMap::from([(
            WonderId(0),
            WonderInstance {
                kind: NaturalWonder::TorresDelPaine,
                tiles: [ne].into_iter().collect(),
            },
        )])
        .into();
        assert_eq!(board.distance(ne, east), Some(1));
        let mut rng = Rng::stock_gameplay(11);
        let mut expected = rng.clone();
        for bound in [6, 3, 2, 1, 3, 2, 1, 3, 2, 1, 3, 2, 1] {
            expected.native_below(bound);
        }
        add_production_bonus(&mut board, &wonders, site, &[nw], &mut rng);
        assert_eq!(rng, expected);
        assert!(board.plots.iter().all(|tile| tile.resource.is_none()));

        let kinds = |terrain, hills, feature| {
            let tile = Plot {
                terrain,
                hills,
                feature,
                ..Plot::default()
            };
            PRODUCTION_BONUSES.map(|resource| accepts(resource, &tile))
        };
        assert_eq!(kinds(Terrain::Grassland, false, None), [false, false, true]);
        assert_eq!(kinds(Terrain::Grassland, true, None), [true, false, true]);
        assert_eq!(kinds(Terrain::Tundra, false, None), [false, true, false]);
        assert_eq!(kinds(Terrain::Tundra, true, None), [true, true, false]);
        assert_eq!(
            kinds(Terrain::Grassland, true, Some(Feature::Woods)),
            [false, true, false]
        );
        assert_eq!(
            kinds(Terrain::Grassland, true, Some(Feature::BurntWoods)),
            [false, false, false]
        );
        for terrain in [Terrain::Plains, Terrain::Desert, Terrain::Snow] {
            assert_eq!(kinds(terrain, true, None), [true, false, false]);
        }
    }
}
