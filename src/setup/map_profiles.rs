use crate::{hex::Board, ids::PlotId, rng::Rng};
use serde::{Deserialize, Serialize};
use std::{ops::Range, str::FromStr};

/// Landmass generation for a new game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MapProfile {
    #[default]
    Continents,
    Pangaea,
    IslandPlates,
}

impl FromStr for MapProfile {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "continents" => Ok(Self::Continents),
            "pangaea" => Ok(Self::Pangaea),
            "island-plates" => Ok(Self::IslandPlates),
            _ => Err("map profile must be continents, pangaea, or island-plates"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tile {
    Water,
    Frontier,
    Land,
}

fn grow_land(
    board: &Board,
    tiles: &mut [Tile],
    rng: &mut Rng,
    center: PlotId,
    target: u32,
    contains: impl Fn(PlotId) -> bool,
) {
    let mut frontier = Vec::new();
    let queue_neighbors = |from, tiles: &mut [Tile], frontier: &mut Vec<PlotId>| {
        for neighbor in board.neighbors(from) {
            let tile = &mut tiles[neighbor.0 as usize];
            if *tile == Tile::Water && contains(neighbor) {
                *tile = Tile::Frontier;
                frontier.push(neighbor);
            }
        }
    };

    // Reserve an interior core before adding connected hexes at random.
    let neighbors = board.neighbors(center);
    let core = || std::iter::once(center).chain(neighbors.iter().copied());
    for plot in core() {
        tiles[plot.0 as usize] = Tile::Land;
    }
    for plot in core() {
        queue_neighbors(plot, tiles, &mut frontier);
    }
    for _ in (1 + neighbors.len() as u32)..target {
        let Some(index) = rng.below(frontier.len() as u32) else {
            break;
        };
        let plot = frontier.swap_remove(index as usize);
        tiles[plot.0 as usize] = Tile::Land;
        queue_neighbors(plot, tiles, &mut frontier);
    }
}

pub(super) fn pangaea(board: &Board, rng: &mut Rng) -> Vec<bool> {
    let (width, height) = (board.width, board.height);
    let mut tiles = vec![Tile::Water; board.plots.len()];
    let y = height / 4 + rng.below(height / 2).unwrap();
    let x = rng.below(width).unwrap();
    let target = width * height * (56 + rng.below(8).unwrap()) / 100;
    let rows = 1..height - 1;
    grow_land(board, &mut tiles, rng, PlotId(y * width + x), target, |p| {
        rows.contains(&(p.0 / width))
    });
    tiles.into_iter().map(|tile| tile == Tile::Land).collect()
}

fn partition(length: u32, parts: u32) -> impl Iterator<Item = Range<u32>> {
    let (base, extra) = (length / parts, length % parts);
    (0..parts).map(move |i| {
        let start = i * base + i.min(extra);
        start..start + base + u32::from(i < extra)
    })
}

pub(super) fn island_plates(board: &Board, rng: &mut Rng) -> Vec<bool> {
    let (width, height) = (board.width, board.height);
    let mut tiles = vec![Tile::Water; board.plots.len()];
    // Setup requires width and height of at least eight. After reserving
    // channels each region is at least 3 by 7, enough for the core ring.
    let chain_count = (height / 9).max(1);
    let islands_per_chain = (width / 9).max(2);
    for mut rows in partition(height, chain_count) {
        let shift = rng.below(width).unwrap();
        // One water row between chains, one water column between islands.
        rows.end -= 1;
        for mut cols in partition(width, islands_per_chain) {
            cols.end -= 1;
            let (w, h) = (cols.end - cols.start, rows.end - rows.start);
            let x = cols.start + 1 + rng.below(w - 2).unwrap();
            let y = rows.start + 1 + rng.below(h - 2).unwrap();
            let center = PlotId(y * width + (x + shift) % width);
            let target = w * h * (45 + rng.below(44).unwrap()) / 100;
            grow_land(board, &mut tiles, rng, center, target, |p| {
                rows.contains(&(p.0 / width))
                    && cols.contains(&((p.0 % width + width - shift) % width))
            });
        }
    }
    tiles.into_iter().map(|tile| tile == Tile::Land).collect()
}
