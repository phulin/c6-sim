use super::natural_wonders::{Ranked, rank};
use crate::{
    geography::{self, NaturalWonder, WonderId, WonderInstance},
    hex::Board,
    ids::PlotId,
    model::{Feature, Terrain},
    query::{is_navigable_water, is_passable_land, is_water},
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn place(
    board: &Board,
    volcanoes: &[PlotId],
    wonders: &BTreeMap<WonderId, WonderInstance>,
) -> BTreeMap<PlotId, u8> {
    let mut candidates = candidates(board, volcanoes, wonders);
    rank(&mut candidates);
    let marked = candidates.len() * 45 / 100;
    candidates
        .into_iter()
        .take(marked)
        .enumerate()
        .map(|(index, candidate)| {
            let elevation = if index < marked / 3 {
                1
            } else if index < 2 * marked / 3 {
                2
            } else {
                3
            };
            (candidate.value, elevation)
        })
        .collect()
}

fn candidates(
    board: &Board,
    volcanoes: &[PlotId],
    wonders: &BTreeMap<WonderId, WonderInstance>,
) -> Vec<Ranked<PlotId>> {
    let wonders: BTreeMap<_, _> = wonders
        .values()
        .flat_map(|wonder| wonder.tiles.iter().map(|&plot| (plot, wonder.kind)))
        .collect();
    // A Natural Wonder can replace a tile's Volcano feature while its site stays registered.
    let volcanoes: BTreeSet<_> = volcanoes
        .iter()
        .copied()
        .filter(|plot| !wonders.contains_key(plot))
        .collect();
    let geometry = board.geometry();
    let lakes: BTreeSet<_> = board
        .ids()
        .filter(|&plot| {
            matches!(
                wonders.get(&plot),
                Some(NaturalWonder::CraterLake | NaturalWonder::DeadSea)
            ) || geography::lake_from_water_knowledge(geometry, plot, |id| {
                Some(is_water(board.get(id).unwrap()))
            }) == Some(true)
        })
        .collect();
    let mut buffer = [PlotId(0); 6];
    board
        .ids()
        .filter_map(|plot| {
            let tile = board.get(plot).unwrap();
            if !is_passable_land(tile) || tile.hills || wonders.contains_key(&plot) {
                return None;
            }
            let neighbors = board.neighbors_into(plot, &mut buffer);
            if !neighbors.iter().any(|&neighbor| {
                is_navigable_water(board.get(neighbor).unwrap())
                    && wonders
                        .get(&neighbor)
                        .is_none_or(|&kind| geography::definition(kind).passable)
            }) || neighbors
                .iter()
                .any(|neighbor| volcanoes.contains(neighbor) || lakes.contains(neighbor))
            {
                return None;
            }
            let score = match tile.feature {
                Some(Feature::Marsh) => 1000,
                Some(Feature::Floodplains) => return None,
                _ => score_coast(board, plot, neighbors, &wonders)?,
            };
            Some(Ranked { value: plot, score })
        })
        .collect()
}

fn score_coast(
    board: &Board,
    plot: PlotId,
    neighbors: &[PlotId],
    wonders: &BTreeMap<PlotId, NaturalWonder>,
) -> Option<u32> {
    let mut score = 500;
    if neighbors
        .iter()
        .any(|&neighbor| board.is_river_crossing(plot, neighbor))
    {
        score += 200;
    }
    for &neighbor in neighbors {
        let tile = board.get(neighbor).unwrap();
        if matches!(tile.feature, Some(Feature::Marsh | Feature::Floodplains)) {
            score += 50;
        }
        if tile.hills || tile.terrain == Terrain::Mountain {
            score -= 50;
        }
        if is_water(tile) {
            if wonders.contains_key(&neighbor) {
                return None;
            }
            score += 50;
        }
    }
    Some(score)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{MapSize, Plot},
        setup::{GameConfig, MapProfile, Rainfall},
    };

    fn wet_duel_config() -> GameConfig {
        GameConfig {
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
        }
    }

    fn lowland_labels(board: &Board, elevation: impl Fn(PlotId) -> Option<u8>) -> Vec<u8> {
        board
            .ids()
            .map(|plot| elevation(plot).unwrap_or(0))
            .collect()
    }

    fn assert_stock_labels(labels: &[u8]) {
        let mut counts = [0; 4];
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for &label in labels {
            counts[usize::from(label)] += 1;
            hash = (hash ^ u64::from(label)).wrapping_mul(0x0100_0000_01b3);
        }
        assert_eq!(counts, [1112, 10, 11, 11]);
        assert_eq!(hash, 0xb2b4_f670_3b59_69ba);
    }

    #[test]
    fn coast_scores_adjacent_features_relief_and_water_independently() {
        let mut board = Board::new(12, 3, true, Plot::default());
        for tile in &mut board.plots[..12] {
            tile.terrain = Terrain::Coast;
        }
        let plot = PlotId(18);
        let (water_neighbors, land_neighbors): (Vec<_>, Vec<_>) = board
            .neighbors(plot)
            .into_iter()
            .partition(|&neighbor| is_water(board.get(neighbor).unwrap()));
        let [water, ice] = water_neighbors[..] else {
            panic!("the test plot has two water neighbors");
        };
        let [hills, river_bank, ..] = land_neighbors[..] else {
            panic!("the test plot has four land neighbors");
        };

        board.get_mut(ice).unwrap().feature = Some(Feature::Ice);
        let hill_tile = board.get_mut(hills).unwrap();
        hill_tile.hills = true;
        hill_tile.feature = Some(Feature::Floodplains);
        assert!(board.set_river(plot, river_bank, true));

        let wonders = BTreeMap::new();
        let score = |board: &Board| {
            candidates(board, &[], &wonders)
                .into_iter()
                .find(|candidate| candidate.value == plot)
                .map(|candidate| candidate.score)
        };
        assert_eq!(score(&board), Some(800));
        board.get_mut(water).unwrap().feature = Some(Feature::Ice);
        assert_eq!(score(&board), None);
    }

    #[test]
    fn marsh_bypasses_water_wonder_scoring_but_keeps_lake_and_volcano_gates() {
        let mut board = Board::new(12, 3, true, Plot::default());
        for tile in &mut board.plots[..12] {
            tile.terrain = Terrain::Coast;
        }
        let plot = PlotId(18);
        let neighbors = board.neighbors(plot);
        let water = neighbors
            .iter()
            .copied()
            .find(|&neighbor| is_water(board.get(neighbor).unwrap()))
            .unwrap();
        let land = neighbors
            .iter()
            .copied()
            .find(|&neighbor| !is_water(board.get(neighbor).unwrap()))
            .unwrap();
        let wonders = BTreeMap::from([(
            WonderId(0),
            WonderInstance {
                kind: NaturalWonder::GalapagosIslands,
                tiles: BTreeSet::from([water]),
            },
        )]);
        let score = |board: &Board, volcanoes: &[PlotId], wonders: &BTreeMap<_, _>| {
            candidates(board, volcanoes, wonders)
                .into_iter()
                .find(|candidate| candidate.value == plot)
                .map(|candidate| candidate.score)
        };
        assert_eq!(score(&board, &[], &wonders), None);
        board.get_mut(plot).unwrap().feature = Some(Feature::Marsh);
        assert_eq!(score(&board, &[], &wonders), Some(1000));
        assert_eq!(score(&board, &[land], &wonders), None);

        let mut volcanic_wonder = wonders.clone();
        volcanic_wonder.insert(
            WonderId(1),
            WonderInstance {
                kind: NaturalWonder::MountVesuvius,
                tiles: BTreeSet::from([land]),
            },
        );
        assert_eq!(score(&board, &[land], &volcanic_wonder), Some(1000));

        let mut lake_wonder = wonders;
        lake_wonder.get_mut(&WonderId(0)).unwrap().kind = NaturalWonder::DeadSea;
        assert_eq!(score(&board, &[], &lake_wonder), None);

        let inland = neighbors
            .iter()
            .copied()
            .find(|neighbor| neighbor.0 / board.width == 2)
            .unwrap();
        board.get_mut(inland).unwrap().terrain = Terrain::Coast;
        assert_eq!(score(&board, &[], &BTreeMap::new()), None);
    }

    #[test]
    fn wet_duel_coastal_lowlands_match_stock_phase() {
        let config = wet_duel_config();
        let mut board = Board::new(config.width, config.height, true, Plot::default());
        let generated =
            super::super::super::generate_stock_map(&mut board, &config, true, None).unwrap();
        let geography = generated.geography.unwrap();
        let wonders = geography.natural_wonders.unwrap();
        assert_eq!(candidates(&board, &generated.volcanoes, &wonders).len(), 72);
        let lowlands = geography.coastal_lowlands.unwrap();
        assert_stock_labels(&lowland_labels(&board, |plot| lowlands.get(&plot).copied()));
    }

    #[test]
    fn unsupported_wonder_pool_defers_lowlands_to_the_fallback() {
        let config = wet_duel_config();
        let mut board = Board::new(config.width, config.height, true, Plot::default());
        let wonder_pool = BTreeSet::from([NaturalWonder::FountainOfYouth]);
        let generated =
            super::super::super::generate_stock_map(&mut board, &config, true, Some(&wonder_pool))
                .unwrap();
        assert!(generated.geography.unwrap().coastal_lowlands.is_none());
    }

    #[test]
    fn new_game_publishes_stock_coastal_lowlands_and_preserves_them_in_snapshots() {
        let rules = std::sync::Arc::new(crate::content::stock_ruleset());
        let config = GameConfig {
            start_position: crate::setup::StartPosition::Balanced,
            ..wet_duel_config()
        };
        let game = crate::setup::new_game(&rules, config).unwrap();
        let labels = |game: &crate::model::Game| {
            let hazards = &game.systems.environment.hazards;
            lowland_labels(&game.board, |plot| hazards[&plot].lowland)
        };
        let expected = labels(&game);
        assert_stock_labels(&expected);

        let snapshot = crate::Simulator::new(rules.clone(), game)
            .unwrap()
            .snapshot_json()
            .unwrap();
        let restored = crate::Simulator::from_snapshot_json(rules, &snapshot)
            .unwrap()
            .game;
        assert_eq!(labels(&restored), expected);
    }
}
