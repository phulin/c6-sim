use super::{columns, shuffle_volcano_candidates};
use crate::{
    geography::{ContinentId, ContinentStamp},
    hex::{Board, Hex, HexGeometry},
    ids::PlotId,
    model::Terrain,
    query::is_water,
    rng::Rng,
};
use std::collections::BTreeMap;

const VOLCANO_WEIGHTS: [f64; 3] = [0.7, 1.0, 1.5];
const MOUNTAIN_CHANCES: [u32; 3] = [42, 24, 6];
const HILL_CHANCES: [u32; 3] = [50, 40, 30];

pub(in crate::setup::map_profiles) fn place(
    board: &mut Board,
    biomes: &[Terrain],
    stamps: &[ContinentStamp],
    world_age: u8,
    rng: &mut Rng,
) -> Vec<PlotId> {
    let labels = continent_labels(board, stamps);
    let land_count = board.plots.iter().filter(|plot| !is_water(plot)).count();
    let age_factor = if world_age < 8 { 8 - world_age } else { 8 };
    let target = land_count as f64 / (f64::from(age_factor) * 50.0);
    let (mut volcanoes, inland) = place_boundary(board, biomes, &labels, stamps, target, rng);
    place_inland(board.geometry(), &mut volcanoes, inland, target, rng);
    volcanoes
}

fn place_boundary(
    board: &mut Board,
    biomes: &[Terrain],
    labels: &[Option<ContinentId>],
    stamps: &[ContinentStamp],
    target: f64,
    rng: &mut Rng,
) -> (Vec<PlotId>, BTreeMap<ContinentId, Vec<PlotId>>) {
    let distances = boundary_distances(board, labels);
    let boundary_count = distances.iter().flatten().count();
    let bounds = VOLCANO_WEIGHTS
        .map(|weight| (boundary_count as f64 / (target * 2.0 / 3.0) * weight) as u16);

    let geometry = board.geometry();
    let mut volcanoes = Vec::new();
    let mut inland: BTreeMap<_, Vec<_>> =
        stamps.iter().map(|stamp| (stamp.id, Vec::new())).collect();
    for (_, _, index) in columns(board.width as usize, board.height as usize) {
        let plot = PlotId(index as u32);
        if is_water(&board.plots[index]) {
            continue;
        }
        let mut neighbors = [PlotId(0); 6];
        let neighbors = geometry.neighbors_into(plot, &mut neighbors);
        let adjacent_mountains = neighbors
            .iter()
            .filter(|&&neighbor| board.plots[neighbor.0 as usize].terrain == Terrain::Mountain)
            .count();
        if adjacent_mountains == 6 || has_nearby_volcano(geometry, &volcanoes, plot, 3) {
            continue;
        }

        if let Some(distance) = distances[index] {
            let radius = distance - 1;
            let tile = &mut board.plots[index];
            let volcano = rng.native_below(bounds[radius]) == 0;
            if volcano {
                volcanoes.push(plot);
            }
            // The distance-three gate has already excluded adjacent Volcanoes.
            if volcano || rng.native_below(100) < MOUNTAIN_CHANCES[radius] {
                tile.terrain = Terrain::Mountain;
                tile.hills = false;
            } else if rng.native_below(100) < HILL_CHANCES[radius] {
                tile.terrain = biomes[index];
                tile.hills = true;
            }
        } else if board.plots[index].terrain == Terrain::Mountain
            && matches!(adjacent_mountains, 0 | 2 | 3)
            && let Some(candidates) = labels[index].and_then(|id| inland.get_mut(&id))
        {
            candidates.push(plot);
        }
    }
    (volcanoes, inland)
}

fn place_inland(
    geometry: HexGeometry,
    volcanoes: &mut Vec<PlotId>,
    mut inland: BTreeMap<ContinentId, Vec<PlotId>>,
    target: f64,
    rng: &mut Rng,
) {
    let remaining = target - volcanoes.len() as f64;
    let total_candidates = inland.values().map(Vec::len).sum::<usize>();
    if remaining > 0.0 && total_candidates > 0 {
        for id in continent_iteration_order(inland.keys().copied()) {
            let candidates = inland.remove(&id).unwrap();
            let quota = remaining * candidates.len() as f64 / total_candidates as f64;
            let mut placed = 0;
            for plot in shuffle_volcano_candidates(candidates, rng) {
                if !has_nearby_volcano(geometry, volcanoes, plot, 4) {
                    volcanoes.push(plot);
                    placed += 1;
                    if placed as f64 >= quota {
                        break;
                    }
                }
            }
        }
    }
}

fn has_nearby_volcano(
    geometry: HexGeometry,
    volcanoes: &[PlotId],
    plot: PlotId,
    radius: u32,
) -> bool {
    volcanoes
        .iter()
        .any(|&volcano| geometry.distance(plot, volcano).unwrap() <= radius)
}

fn continent_labels(board: &Board, stamps: &[ContinentStamp]) -> Vec<Option<ContinentId>> {
    let mut labels = vec![None; board.plots.len()];
    for stamp in stamps {
        for &plot in &stamp.plots {
            labels[plot.0 as usize] = Some(stamp.id);
        }
    }
    labels
}

fn boundary_distances(board: &Board, labels: &[Option<ContinentId>]) -> Vec<Option<usize>> {
    board
        .ids()
        .map(|plot| {
            let continent = labels[plot.0 as usize]?;
            if is_water(&board.plots[plot.0 as usize]) {
                return None;
            }
            boundary_distance(board, labels, plot, continent)
        })
        .collect()
}

fn boundary_distance(
    board: &Board,
    labels: &[Option<ContinentId>],
    plot: PlotId,
    continent: ContinentId,
) -> Option<usize> {
    let geometry = board.geometry();
    let origin = geometry.hex(plot).unwrap();
    for radius in 1i32..=3 {
        let mut hex = Hex {
            q: origin.q - radius,
            r: origin.r + radius,
        };
        for direction in 0..6 {
            for _ in 0..radius {
                if let Some(other) = geometry.id_at(hex)
                    && labels[other.0 as usize] != Some(continent)
                    && !is_water(&board.plots[other.0 as usize])
                {
                    return Some(radius as usize);
                }
                hex = hex.neighbor(direction);
            }
        }
    }
    None
}

// The stock script visits numeric keys in array order, then hash-slot order.
fn continent_iteration_order(ids: impl IntoIterator<Item = ContinentId>) -> Vec<ContinentId> {
    let mut inserted = Vec::new();
    let mut array_capacity = 0;
    let mut hash = Vec::new();
    for id in ids {
        inserted.push(id);
        if is_array_key(id, array_capacity) || insert_hash(&mut hash, id) {
            continue;
        }

        let mut capacity = 1;
        while capacity / 2 < inserted.len() {
            let population = inserted
                .iter()
                .filter(|&&key| is_array_key(key, capacity))
                .count();
            if population > capacity / 2 {
                array_capacity = capacity;
            }
            capacity *= 2;
        }
        let hash_population = inserted
            .iter()
            .filter(|&&key| !is_array_key(key, array_capacity))
            .count();
        let hash_capacity = if hash_population > 0 {
            hash_population.next_power_of_two()
        } else {
            0
        };
        let previous = std::mem::replace(&mut hash, vec![None; hash_capacity]);
        // Rehash reinserts the old hash slots in reverse order before the new key.
        for key in previous.into_iter().rev().flatten().chain([id]) {
            if !is_array_key(key, array_capacity) {
                let inserted = insert_hash(&mut hash, key);
                debug_assert!(inserted);
            }
        }
    }
    inserted
        .into_iter()
        .filter(|&id| is_array_key(id, array_capacity))
        .chain(hash.into_iter().flatten())
        .collect()
}

fn is_array_key(id: ContinentId, capacity: usize) -> bool {
    id.0 != 0 && id.0 as usize <= capacity
}

fn insert_hash(hash: &mut [Option<ContinentId>], id: ContinentId) -> bool {
    if hash.is_empty() {
        return false;
    }
    let home = |id: ContinentId| id.0 as usize & (hash.len() - 1);
    let index = home(id);
    if let Some(incumbent) = hash[index] {
        let Some(free) = hash.iter().rposition(Option::is_none) else {
            return false;
        };
        if home(incumbent) == index {
            hash[free] = Some(id);
            return true;
        }
        hash[free] = Some(incumbent);
    }
    hash[index] = Some(id);
    true
}

#[cfg(test)]
mod tests {
    use super::super::{MapOptions, continents, generate_base_terrain_with_biomes};
    use super::*;
    use crate::model::{MapSize, Plot};
    use crate::setup::GameConfig;

    fn hash(bytes: impl IntoIterator<Item = u8>) -> u64 {
        bytes.into_iter().fold(0xcbf29ce484222325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        })
    }

    fn native_terrain(plot: &Plot, biome: Terrain) -> i16 {
        let mountain = plot.terrain == Terrain::Mountain;
        let base = match if mountain { biome } else { plot.terrain } {
            Terrain::Grassland => 0,
            Terrain::Plains => 3,
            Terrain::Desert => 6,
            Terrain::Tundra => 9,
            Terrain::Snow => 12,
            Terrain::Coast => return 15,
            Terrain::Ocean => return 16,
            Terrain::Mountain => unreachable!(),
        };
        base + if mountain { 2 } else { i16::from(plot.hills) }
    }

    #[test]
    fn tiny_pangaea_setup_registers_stock_volcanoes() {
        use crate::setup::{MapProfile, new_game};

        let config = GameConfig {
            map_size: MapSize::Tiny,
            map_profile: MapProfile::Pangaea,
            width: 60,
            height: 38,
            seed: 591945,
            map_seed: Some(917431),
            major_players: 4,
            ..GameConfig::default()
        };
        let game = new_game(&crate::content::stock_ruleset(), config).unwrap();
        let mut volcanoes: Vec<_> = game
            .systems
            .environment
            .volcano_sites
            .as_ref()
            .unwrap()
            .iter()
            .map(|site| site.plot)
            .collect();
        volcanoes.sort_unstable();
        assert_eq!(volcanoes.len(), 5);
        assert!(
            volcanoes
                .iter()
                .all(|&id| game.board.get(id).unwrap().terrain == Terrain::Mountain)
        );
        assert_eq!(
            hash(volcanoes.into_iter().flat_map(|id| id.0.to_le_bytes())),
            0x5a004906e89ad54f
        );
    }

    #[test]
    fn tiny_pangaea_boundary_relief_matches_the_stock_checkpoint() {
        let config = GameConfig {
            map_size: MapSize::Tiny,
            map_seed: Some(917431),
            ..GameConfig::default()
        };
        let mut board = Board::new(60, 38, true, Plot::default());
        let mut rng = Rng::stock_gameplay(config.map_seed.unwrap());
        let options = MapOptions::resolve(&config, &mut rng);
        let (_, biomes) = generate_base_terrain_with_biomes(&mut board, &mut rng, &options);
        let stamps = continents::stamp(&board, config.map_size, &mut rng);
        let labels = continent_labels(&board, &stamps);
        let distances = boundary_distances(&board, &labels);
        assert_eq!(distances.iter().flatten().count(), 206);
        assert_eq!(rng.state, 0xa27cc20f);

        let before = board.plots.clone();
        let target = 3.68;
        let (mut volcanoes, inland) =
            place_boundary(&mut board, &biomes, &labels, &stamps, target, &mut rng);
        assert_eq!(rng.state, 0x0133b40e);
        assert_eq!(volcanoes.len(), 3);
        assert_eq!(inland[&ContinentId(12)].len(), 6);
        assert_eq!(inland[&ContinentId(14)].len(), 3);
        assert_eq!(
            board
                .plots
                .iter()
                .filter(|plot| plot.terrain == Terrain::Mountain)
                .count(),
            62
        );
        assert_eq!(board.plots.iter().filter(|plot| plot.hills).count(), 254);
        assert_eq!(
            board
                .plots
                .iter()
                .zip(before)
                .filter(
                    |(plot, before)| (plot.terrain, plot.hills) != (before.terrain, before.hills)
                )
                .count(),
            79
        );

        place_inland(board.geometry(), &mut volcanoes, inland, target, &mut rng);
        assert_eq!(rng.state, 0x6e33a427);
        assert_eq!(volcanoes.len(), 5);
        assert_eq!(labels[volcanoes[3].0 as usize], Some(ContinentId(12)));
        assert_eq!(labels[volcanoes[4].0 as usize], Some(ContinentId(14)));
        assert_eq!(
            hash(
                board
                    .ids()
                    .filter(|id| volcanoes.contains(id))
                    .flat_map(|id| id.0.to_le_bytes())
            ),
            0x5a004906e89ad54f,
        );
        assert_eq!(
            hash(
                board
                    .plots
                    .iter()
                    .zip(biomes)
                    .flat_map(|(plot, biome)| native_terrain(plot, biome).to_le_bytes())
            ),
            0x9f91786f9eac0c50,
        );
    }

    #[test]
    fn boundary_distance_wraps_and_excludes_named_water() {
        let mut board = Board::new(
            10,
            2,
            true,
            Plot {
                terrain: Terrain::Coast,
                ..Plot::default()
            },
        );
        let mut labels = vec![None; board.plots.len()];
        labels[0] = Some(ContinentId(12));
        labels[9] = Some(ContinentId(14));
        for index in [0, 8] {
            board.plots[index].terrain = Terrain::Mountain;
        }
        let distances = boundary_distances(&board, &labels);
        assert_eq!(distances[0], Some(2));
        assert_eq!(distances[8], None);
        assert_eq!(distances[9], None);
    }

    #[test]
    fn interior_continents_use_native_numeric_iteration_order() {
        let order = |ids: &[u32]| {
            continent_iteration_order(ids.iter().copied().map(ContinentId))
                .into_iter()
                .map(|id| id.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(order(&[12, 14]), [12, 14]);
        assert_eq!(order(&[13, 14]), [14, 13]);
        assert_eq!(order(&[0, 1, 2, 4, 12, 16]), [1, 2, 4, 12, 16, 0]);
        assert_eq!(order(&[8, 12, 16, 19]), [12, 8, 16, 19]);
    }
}
