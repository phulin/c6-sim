use super::natural_wonders::{Ranked, rank};
use super::{ResourcePlacements, record_resource_placement};
use crate::{
    geography::{ContinentStamp, NaturalWonder, WonderId, WonderInstance},
    hex::Board,
    ids::PlotId,
    model::{Feature, Plot, ResourceKind, Terrain},
    query::is_water,
    rng::Rng,
    setup::resource_options::stock_budgets::{ResourcePass, StockResource, StockResourceBudgets},
};
use std::collections::{BTreeMap, BTreeSet};

/// Mutates the fresh stock board and returns resource deposits in placement order.
pub(super) fn place(
    board: &mut Board,
    stamps: &[ContinentStamp],
    wonders: &BTreeMap<WonderId, WonderInstance>,
    starts: &BTreeSet<PlotId>,
    budgets: &StockResourceBudgets,
    rng: &mut Rng,
) -> ResourcePlacements {
    let mut catalog = shuffled_catalog(rng);
    let wonder_tiles: BTreeMap<_, _> = wonders
        .values()
        .flat_map(|wonder| wonder.tiles.iter().map(|&plot| (plot, wonder.kind)))
        .collect();
    let mut continents: Vec<_> = stamps
        .iter()
        .filter(|stamp| !stamp.plots.is_empty())
        .collect();
    continents.sort_unstable_by_key(|stamp| stamp.id);

    let mut placed = ResourcePlacements::default();
    for continent in continents {
        let mut selected = select_types(&mut catalog).into_iter();
        let quotas = budgets.land_luxury(continent, &mut selected);
        let mut plots = continent.plots.clone();
        plots.sort_unstable();
        for quota in quotas {
            let candidates =
                rank_candidates(board, &plots, &quota.resource, &wonder_tiles, starts, rng);
            for candidate in candidates.into_iter().take(quota.plots) {
                board.get_mut(candidate.value).unwrap().resource = Some(quota.resource.clone());
                record_resource_placement(&mut placed, candidate.value, &quota.resource);
            }
        }
    }
    placed
}

fn rank_candidates(
    board: &Board,
    plots: &[PlotId],
    resource: &ResourceKind,
    wonder_tiles: &BTreeMap<PlotId, NaturalWonder>,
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
            || wonder_tiles.contains_key(&plot)
            || !accepts(resource, tile)
        {
            continue;
        }
        let neighbors = board.neighbors_into(plot, &mut neighbor_buffer);
        if neighbors.iter().any(|id| {
            board.get(*id).unwrap().feature == Some(Feature::Ice)
                || wonder_tiles.get(id) == Some(&NaturalWonder::TorresDelPaine)
        }) || (resource.as_str() == "amber"
            && !neighbors
                .iter()
                .any(|&id| !is_water(board.get(id).unwrap())))
        {
            continue;
        }
        let roll = rng.native_below(100);
        // At this generation stage every deposit carries one unit.
        let adjacent = neighbors
            .iter()
            .filter(|&&id| board.get(id).unwrap().resource.is_some())
            .count();
        // Multiply the stock score by three to compare the two bases exactly.
        let base = match adjacent {
            0 => 400,
            1 => 200,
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

fn shuffled_catalog(rng: &mut Rng) -> Vec<StockResource> {
    let mut unshuffled = ResourcePass::LandLuxury.catalog().to_vec();
    (0..unshuffled.len())
        .map(|_| {
            let index = rng.native_below(unshuffled.len() as u16) as usize;
            unshuffled.remove(index)
        })
        .collect()
}

fn select_types(catalog: &mut Vec<StockResource>) -> Vec<StockResource> {
    let mut chosen = Vec::with_capacity(4);
    let (mut index, mut failures) = (0, 0);
    // The index advances in the shrinking catalog and restarts on exhaustion.
    while chosen.len() < 4 && failures < 2 {
        if index < catalog.len() {
            chosen.push(catalog.remove(index));
            index += 1;
            failures = 0;
        }
        if index >= catalog.len() {
            index = 0;
            failures += 1;
        }
    }
    chosen
}

/// The stock map generator tests the live feature or bare terrain independently.
fn accepts(kind: &ResourceKind, plot: &Plot) -> bool {
    use Feature::*;
    use Terrain::*;

    let resource = kind.as_str();
    if let Some(feature) = plot.feature {
        return match feature {
            Woods => matches!(
                resource,
                "dyes"
                    | "furs"
                    | "ivory"
                    | "silk"
                    | "spices"
                    | "tobacco"
                    | "truffles"
                    | "wine"
                    | "amber"
            ),
            Rainforest => matches!(
                resource,
                "cocoa"
                    | "coffee"
                    | "diamonds"
                    | "dyes"
                    | "ivory"
                    | "spices"
                    | "tobacco"
                    | "truffles"
                    | "amber"
            ),
            Floodplains => matches!(resource, "cotton" | "sugar"),
            Marsh => matches!(resource, "sugar" | "truffles"),
            _ => false,
        };
    }

    let ground = (plot.terrain, plot.hills);
    match resource {
        "citrus" | "cotton" | "tobacco" | "wine" => matches!(ground, (Grassland | Plains, false)),
        "coffee" | "olives" => ground == (Grassland, false),
        "diamonds" => matches!(ground, (Desert | Grassland | Plains | Tundra, true)),
        "furs" => ground == (Tundra, false),
        "gypsum" => matches!(ground, (Plains, _) | (Desert | Tundra, true)),
        "incense" => matches!(ground, (Desert | Plains, false)),
        "ivory" => matches!(ground, (Plains, _) | (Desert, false)),
        "jade" => matches!(ground, (Grassland | Plains | Tundra, false)),
        "marble" => matches!(ground, (Grassland, _) | (Plains, true)),
        "mercury" => ground == (Plains, false),
        "salt" => matches!(ground, (Desert | Plains | Tundra, false)),
        "silver" => matches!(ground, (Desert | Tundra, _)),
        "tea" => plot.terrain == Grassland,
        "amber" => ground == (Coast, false),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geography::ContinentId,
        ids::CityId,
        setup::{MapProfile, Resources, StartPosition},
    };

    #[test]
    fn shuffles_full_catalog_and_consumes_successive_indices() {
        let mut rng = Rng::stock_gameplay(0xa41e_a0da);
        let mut expected = rng.clone();
        for bound in (1..=24).rev() {
            expected.native_below(bound);
        }
        let mut catalog = shuffled_catalog(&mut rng);
        assert_eq!(rng, expected);
        assert_eq!(catalog.len(), 24);
        let chosen = |catalog: &mut Vec<_>| {
            select_types(catalog)
                .into_iter()
                .map(StockResource::kind)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            chosen(&mut catalog),
            ["olives", "spices", "cocoa", "silver"].map(ResourceKind::from),
        );

        let ordered = ResourcePass::LandLuxury.catalog();
        let mut tail = ordered[..5].to_vec();
        assert_eq!(
            chosen(&mut tail),
            ["citrus", "coffee", "diamonds", "cocoa"].map(ResourceKind::from),
        );
        assert_eq!(chosen(&mut tail), [ResourceKind::from("cotton")]);
        assert!(chosen(&mut tail).is_empty());
    }

    #[test]
    fn each_continent_consumes_types_even_without_placements() {
        let mut board = Board::new(5, 1, false, Plot::default());
        board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Mountain;
        for plot in [PlotId(1), PlotId(3)] {
            board.get_mut(plot).unwrap().terrain = Terrain::Plains;
        }
        let stamps = [
            ContinentStamp {
                id: ContinentId(5),
                name: "Asia",
                plots: vec![PlotId(4), PlotId(2), PlotId(3), PlotId(1)],
            },
            ContinentStamp {
                id: ContinentId(3),
                name: "Nena",
                plots: vec![PlotId(0)],
            },
        ];
        let mut rng = Rng::stock_gameplay(0xa41e_a0da);
        let budgets = StockResourceBudgets::new(
            Resources::Standard,
            MapProfile::Pangaea,
            StartPosition::Standard,
            &mut rng,
        );
        let placed = place(
            &mut board,
            &stamps,
            &BTreeMap::new(),
            &BTreeSet::new(),
            &budgets,
            &mut rng,
        );
        assert_eq!(
            placed
                .iter()
                .map(|(_, kind)| kind.as_str())
                .collect::<Vec<_>>(),
            ["mercury", "salt"]
        );
        assert!(
            placed
                .iter()
                .all(|(plot, kind)| { board.get(*plot).unwrap().resource.as_ref() == Some(kind) })
        );
    }

    #[test]
    fn live_feature_replaces_bare_terrain_lookup() {
        let mut plot = Plot {
            terrain: Terrain::Desert,
            hills: true,
            ..Plot::default()
        };
        let accepts_kind = |kind: &str, plot: &Plot| accepts(&ResourceKind::from(kind), plot);
        assert!(accepts_kind("silver", &plot));
        assert!(!accepts_kind("cotton", &plot));
        assert!(!accepts_kind("cocoa", &plot));
        plot.feature = Some(Feature::Floodplains);
        assert!(!accepts_kind("silver", &plot));
        assert!(accepts_kind("cotton", &plot));
        assert!(accepts_kind("sugar", &plot));
        plot.feature = Some(Feature::Rainforest);
        assert!(accepts_kind("cocoa", &plot));
        assert!(!accepts_kind("cotton", &plot));
    }

    #[test]
    fn candidate_gates_apply_before_draw_except_for_adjacent_resource_limit() {
        let mut board = Board::new(
            36,
            5,
            false,
            Plot {
                terrain: Terrain::Ocean,
                ..Plot::default()
            },
        );
        let plots: Vec<_> = (3..36).step_by(4).map(|col| PlotId(72 + col)).collect();
        for &plot in &plots {
            board.get_mut(plot).unwrap().terrain = Terrain::Desert;
        }
        let neighbors = |board: &Board, index: usize| board.neighbors(plots[index]);
        board.get_mut(neighbors(&board, 0)[0]).unwrap().resource = Some("silver".into());
        for plot in neighbors(&board, 1).into_iter().take(2) {
            board.get_mut(plot).unwrap().resource = Some("silver".into());
        }
        board.get_mut(neighbors(&board, 3)[0]).unwrap().feature = Some(Feature::Ice);
        let wonders = [
            (neighbors(&board, 4)[0], NaturalWonder::TorresDelPaine),
            (plots[5], NaturalWonder::TorresDelPaine),
        ]
        .into();
        let starts = [plots[6]].into();
        board.get_mut(plots[7]).unwrap().city = Some(CityId(0));
        board.get_mut(plots[8]).unwrap().resource = Some("silver".into());

        let mut rng = Rng::stock_gameplay(947);
        let mut expected = rng.clone();
        let adjacent_roll = expected.native_below(100);
        expected.native_below(100);
        let bare_roll = expected.native_below(100);
        let candidates: Vec<_> = rank_candidates(
            &board,
            &plots,
            &"silver".into(),
            &wonders,
            &starts,
            &mut rng,
        )
        .into_iter()
        .map(|candidate| (candidate.value, candidate.score))
        .collect();
        assert_eq!(rng, expected);
        let mut expected_candidates = [
            (plots[0], 200 + 3 * adjacent_roll),
            (plots[2], 400 + 3 * bare_roll),
        ];
        expected_candidates.sort_unstable_by_key(|&(_, score)| std::cmp::Reverse(score));
        assert_eq!(candidates, expected_candidates);
    }

    #[test]
    fn amber_rolls_on_stamped_coast_with_land_neighbor() {
        let mut board = Board::new(
            8,
            4,
            false,
            Plot {
                terrain: Terrain::Coast,
                ..Plot::default()
            },
        );
        let sites = [PlotId(9), PlotId(14)];
        let mountain = board.neighbors(sites[0])[0];
        board.get_mut(mountain).unwrap().terrain = Terrain::Mountain;
        let mut rng = Rng::stock_gameplay(61);
        let mut expected = rng.clone();
        let roll = expected.native_below(100);
        let candidates = rank_candidates(
            &board,
            &sites,
            &"amber".into(),
            &BTreeMap::new(),
            &BTreeSet::new(),
            &mut rng,
        );
        assert_eq!(rng, expected);
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].value, sites[0]);
        assert_eq!(candidates[0].score, 400 + 3 * roll);
    }

    #[test]
    fn wet_duel_matches_stock_land_luxury_pass() {
        use crate::{
            model::MapSize,
            setup::{GameConfig, Rainfall},
        };

        let config = GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            width: 44,
            height: 26,
            seed: 591945,
            map_seed: Some(917431),
            rainfall: Rainfall::Wet,
            major_players: 2,
            city_states: 0,
            ..GameConfig::default()
        };
        let mut board = Board::new(config.width, config.height, true, Plot::default());
        let mut rng = Rng::stock_gameplay(config.map_seed.unwrap());
        let generated = super::super::generate(&mut board, &config, None, &mut rng);
        assert_eq!(rng.state, 0xa41e_a0da);
        let stamps = generated.continent_stamps;
        assert_eq!(stamps.len(), 1);
        assert_eq!(stamps[0].id, ContinentId(27));
        assert_eq!(stamps[0].plots.len(), 460);
        let wonders = generated.geography.unwrap().natural_wonders.unwrap();
        let budgets = StockResourceBudgets::new(
            config.resources,
            config.map_profile,
            config.start_position,
            &mut rng,
        );
        let mut placed = place(
            &mut board,
            &stamps,
            &wonders,
            &BTreeSet::new(),
            &budgets,
            &mut rng,
        );
        assert_eq!(placed.len(), 24);
        let kinds = ["olives", "spices", "cocoa", "silver"];
        for (block, kind) in placed.chunks_exact(6).zip(kinds) {
            assert!(block.iter().all(|(plot, resource)| {
                resource.as_str() == kind
                    && board.get(*plot).unwrap().resource.as_ref() == Some(resource)
            }));
        }
        assert_eq!(rng.state, 0xfb2c_6478);

        let hash = |placements: &[(PlotId, ResourceKind)]| {
            placements
                .iter()
                .flat_map(|(plot, kind)| {
                    let ordinal = kinds.iter().position(|&key| kind.as_str() == key).unwrap() as u8;
                    plot.0.to_le_bytes().into_iter().chain([ordinal])
                })
                .fold(0xcbf29ce484222325_u64, |hash, byte| {
                    (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
                })
        };
        assert_eq!(hash(&placed), 0x9f1ea5cfda1de17e);
        placed.sort_unstable_by_key(|(plot, _)| *plot);
        assert_eq!(hash(&placed), 0xb0fb346eccf56a7e);
    }
}
