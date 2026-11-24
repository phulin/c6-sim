use super::shuffled_continent_names;
use crate::{
    geography::{ContinentStamp, lake_from_water_knowledge},
    hex::{Board, Hex, HexGeometry},
    ids::PlotId,
    model::{MapSize, Terrain},
    query::is_water,
    rng::Rng,
};

const FLOOD_DIRECTIONS: [usize; 6] = [5, 3, 1, 2, 0, 4];

pub(in crate::setup::map_profiles) fn continent_count(size: MapSize) -> usize {
    match size {
        MapSize::Duel => 1,
        MapSize::Tiny => 2,
        MapSize::Small => 3,
        MapSize::Standard => 4,
        MapSize::Large => 5,
        MapSize::Huge => 6,
    }
}

pub(in crate::setup::map_profiles) fn stamp(
    board: &Board,
    size: MapSize,
    rng: &mut Rng,
) -> Vec<ContinentStamp> {
    let requested = continent_count(size);
    let names = shuffled_continent_names(rng);

    let geometry = board.geometry();
    let (areas, area_at) = land_areas(board);
    let primary = allocate(&areas, requested);
    let mut labels = vec![None; board.plots.len()];
    let mut named = 0;
    for &(index, slots) in &primary {
        let area = &areas[index];
        if slots > 1 {
            let permitted = permitted_plots(geometry, &area_at, index);
            if let Some(seeds) = select_seeds(geometry, &permitted, slots) {
                let mut marks = vec![None; labels.len()];
                flood(
                    geometry,
                    &mut marks,
                    seeds
                        .iter()
                        .copied()
                        .enumerate()
                        .map(|(seed, hex)| (hex, named + seed)),
                    |plot| permitted[plot.0 as usize],
                );
                for (label, mark) in labels.iter_mut().zip(marks) {
                    if mark.is_some() {
                        *label = mark;
                    }
                }
                named += seeds.len();
                continue;
            }
        }
        if !area.impassable {
            for plot in &area.plots {
                labels[plot.0 as usize] = Some(named);
            }
            named += 1;
        }
    }
    fill_secondary(board, &areas, &primary, &mut labels);
    fill_land_and_lakes(board, &mut labels);

    let mut stamps: Vec<_> = names[..named]
        .iter()
        .map(|&(id, name)| ContinentStamp {
            id,
            name,
            plots: Vec::new(),
        })
        .collect();
    for (plot, label) in board.ids().zip(labels) {
        if let Some(label) = label {
            stamps[label].plots.push(plot);
        }
    }
    stamps
}

struct Area {
    impassable: bool,
    plots: Vec<PlotId>,
}

fn land_areas(board: &Board) -> (Vec<Area>, Vec<Option<usize>>) {
    let geometry = board.geometry();
    let mut areas = Vec::new();
    let mut area_at = vec![None; board.plots.len()];
    let mut neighbors = [PlotId(0); 6];
    for plot in board.ids() {
        let tile = board.get(plot).unwrap();
        if area_at[plot.0 as usize].is_some() || is_water(tile) {
            continue;
        }
        let index = areas.len();
        // Terrain and relief are present when the continent stage runs.
        let impassable = tile.terrain == Terrain::Mountain;
        let mut plots = vec![plot];
        area_at[plot.0 as usize] = Some(index);
        let mut head = 0;
        while head < plots.len() {
            for &next in geometry.neighbors_into(plots[head], &mut neighbors) {
                let tile = board.get(next).unwrap();
                let area = &mut area_at[next.0 as usize];
                if area.is_none()
                    && !is_water(tile)
                    && (tile.terrain == Terrain::Mountain) == impassable
                {
                    *area = Some(index);
                    plots.push(next);
                }
            }
            head += 1;
        }
        areas.push(Area { impassable, plots });
    }
    (areas, area_at)
}

fn allocate(areas: &[Area], requested: usize) -> Vec<(usize, usize)> {
    let area_size = |index: usize| areas[index].plots.len();
    let mut order: Vec<_> = (0..areas.len()).collect();
    order.sort_by_key(|&index| std::cmp::Reverse(area_size(index)));
    let Some(&largest) = order.first() else {
        return Vec::new();
    };
    let land = areas.iter().map(|area| area.plots.len()).sum::<usize>();
    let mut cutoff = land / requested / 3;
    if area_size(largest) < cutoff {
        let Some(&last) = order.get(requested - 1) else {
            return Vec::new();
        };
        cutoff = area_size(last);
    }
    let mut primary: Vec<_> = order
        .into_iter()
        .take_while(|&index| area_size(index) > cutoff)
        .take(requested)
        .map(|index| (index, 1))
        .collect();
    let allocated = primary.len();
    if primary.is_empty() {
        // The fallback inserts one initial slot without advancing the count.
        primary.push((largest, 1));
    }
    let ratio = |(index, slots): (usize, usize)| area_size(index) as f32 / slots as f32;
    for _ in allocated..requested {
        primary[0].1 += 1;
        let updated = ratio(primary[0]);
        let position = primary[1..].partition_point(|&entry| updated <= ratio(entry));
        primary[..=position].rotate_left(1);
    }
    primary
}

fn permitted_plots(geometry: HexGeometry, area_at: &[Option<usize>], index: usize) -> Vec<bool> {
    let area = Some(index);
    let mut neighbors = [PlotId(0); 6];
    area_at
        .iter()
        .enumerate()
        .map(|(id, &current)| {
            current == area
                || (current.is_some()
                    && geometry
                        .neighbors_into(PlotId(id as u32), &mut neighbors)
                        .iter()
                        .filter(|&&plot| area_at[plot.0 as usize] == area)
                        .count()
                        >= 5)
        })
        .collect()
}

fn adjacent(geometry: HexGeometry, hex: Hex) -> impl Iterator<Item = (Hex, PlotId)> {
    FLOOD_DIRECTIONS
        .into_iter()
        .map(move |direction| hex.neighbor(direction))
        .filter_map(move |next| Some((next, geometry.id_at(next)?)))
}

fn flood(
    geometry: HexGeometry,
    marks: &mut [Option<usize>],
    roots: impl Iterator<Item = (Hex, usize)>,
    mut permitted: impl FnMut(PlotId) -> bool,
) -> Option<Hex> {
    // Keep raw axial coordinates in the queue across the wrap seam.
    let mut queue: Vec<_> = roots.collect();
    // Claim all seed positions before expanding the first frontier.
    for &(root, label) in &queue {
        let plot = geometry.id_at(root).unwrap();
        marks[plot.0 as usize].get_or_insert(label);
    }
    let mut head = 0;
    while head < queue.len() {
        let (hex, label) = queue[head];
        for (next, plot) in adjacent(geometry, hex) {
            let mark = &mut marks[plot.0 as usize];
            if mark.is_none() && permitted(plot) {
                *mark = Some(label);
                queue.push((next, label));
            }
        }
        head += 1;
    }
    queue.last().map(|&(hex, _)| hex)
}

fn select_seeds(geometry: HexGeometry, permitted: &[bool], slots: usize) -> Option<Vec<Hex>> {
    let is_permitted = |plot: PlotId| permitted[plot.0 as usize];
    let allowed = || {
        permitted
            .iter()
            .enumerate()
            .filter(|&(_, &allowed)| allowed)
            .map(|(index, _)| geometry.hex(PlotId(index as u32)).unwrap())
    };
    let first = allowed().next()?;
    let mut marks = vec![None; permitted.len()];
    flood(geometry, &mut marks, [(first, 0)].into_iter(), is_permitted);
    if allowed().any(|plot| marks[geometry.id_at(plot).unwrap().0 as usize].is_none()) {
        return None;
    }

    let boundary: Vec<_> = allowed()
        .filter(|&hex| adjacent(geometry, hex).any(|(_, plot)| !is_permitted(plot)))
        .collect();
    let mut seeds = Vec::new();
    for _ in 0..slots {
        marks.fill(None);
        let roots = boundary.iter().chain(&seeds).map(|&hex| (hex, 0));
        // A completely permitted board has no valid boundary root.
        let seed = flood(geometry, &mut marks, roots, is_permitted)?;
        if seeds.contains(&seed) {
            break;
        }
        seeds.push(seed);
    }
    Some(seeds)
}

fn boundary_roots<'a>(
    geometry: HexGeometry,
    marks: &'a [Option<usize>],
) -> impl Iterator<Item = (Hex, usize)> + 'a {
    marks.iter().enumerate().filter_map(move |(index, label)| {
        let label = (*label)?;
        let hex = geometry.hex(PlotId(index as u32)).unwrap();
        adjacent(geometry, hex)
            .any(|(_, plot)| marks[plot.0 as usize].is_none())
            .then_some((hex, label))
    })
}

fn fill_secondary(
    board: &Board,
    areas: &[Area],
    primary: &[(usize, usize)],
    labels: &mut [Option<usize>],
) {
    let geometry = board.geometry();
    let mut marks: Vec<_> = board
        .plots
        .iter()
        .zip(labels.iter())
        .map(|(plot, &label)| match plot.terrain {
            Terrain::Mountain => None,
            _ => label,
        })
        .collect();
    let mut roots: Vec<_> = boundary_roots(geometry, &marks).collect();
    // Stable sorting preserves plot order within each continent.
    roots.sort_by_key(|&(_, label)| label);
    flood(geometry, &mut marks, roots.into_iter(), |_| true);

    for (index, area) in areas.iter().enumerate() {
        if area.impassable || primary.iter().any(|&(candidate, _)| candidate == index) {
            continue;
        }
        let mut q = 0;
        let mut r = 0;
        for &plot in &area.plots {
            let hex = geometry.hex(plot).unwrap();
            q += i64::from(hex.q);
            r += i64::from(hex.r);
        }
        let size = area.plots.len() as i64;
        let centroid = Hex {
            q: (q / size) as i32,
            r: (r / size) as i32,
        };
        if let Some(label) = geometry
            .id_at(centroid)
            .and_then(|plot| marks[plot.0 as usize])
        {
            for &plot in &area.plots {
                labels[plot.0 as usize].get_or_insert(label);
            }
        }
    }
}

fn fill_land_and_lakes(board: &Board, labels: &mut [Option<usize>]) {
    let geometry = board.geometry();
    let mut marks = labels.to_vec();
    let roots: Vec<_> = boundary_roots(geometry, &marks).collect();
    flood(geometry, &mut marks, roots.into_iter(), |_| true);
    let water_at = |plot| Some(is_water(board.get(plot).unwrap()));
    for (plot, (label, mark)) in board.ids().zip(labels.iter_mut().zip(marks)) {
        if label.is_none()
            && mark.is_some()
            && (water_at(plot) == Some(false)
                || lake_from_water_knowledge(geometry, plot, water_at) == Some(true))
        {
            *label = mark;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{geography::ContinentId, model::Plot};

    fn board_from_rows(rows: &[&str], wrap_x: bool) -> Board {
        let mut board = Board::new(
            rows[0].len() as u32,
            rows.len() as u32,
            wrap_x,
            Plot::default(),
        );
        for (tile, terrain) in board
            .plots
            .iter_mut()
            .zip(rows.iter().flat_map(|row| row.bytes()))
        {
            tile.terrain = match terrain {
                b'~' => Terrain::Ocean,
                b'.' => Terrain::Grassland,
                b'^' => Terrain::Mountain,
                _ => panic!("unknown fixture terrain"),
            };
        }
        board
    }

    #[test]
    fn tiny_pangaea_stamps_match_the_stock_map_checkpoint() {
        use super::super::{MapOptions, generate_base_terrain};
        use crate::setup::GameConfig;

        let config = GameConfig {
            map_size: MapSize::Tiny,
            map_seed: Some(917431),
            ..GameConfig::default()
        };
        let mut board = Board::new(60, 38, true, Plot::default());
        let mut rng = Rng::stock_gameplay(config.map_seed.unwrap());
        let options = MapOptions::resolve(&config, &mut rng);
        generate_base_terrain(&mut board, &mut rng, &options);
        assert_eq!(rng.state, 0x24ce42f8);

        let stamps = stamp(&board, config.map_size, &mut rng);
        assert_eq!(rng.state, 0xa27cc20f);
        assert_eq!(
            stamps
                .iter()
                .map(|stamp| (stamp.id.0, stamp.plots.len()))
                .collect::<Vec<_>>(),
            [(12, 555), (14, 365)],
        );
        let mut labels = vec![u32::MAX; board.plots.len()];
        for stamp in stamps {
            for plot in stamp.plots {
                assert!(!is_water(board.get(plot).unwrap()));
                assert_eq!(labels[plot.0 as usize], u32::MAX);
                labels[plot.0 as usize] = stamp.id.0;
            }
        }
        assert_eq!(
            labels.iter().filter(|&&label| label == u32::MAX).count(),
            1360
        );
        assert_eq!(label_hash(labels), 0xb4cc0663753eb4ff);
    }

    fn label_hash(labels: impl IntoIterator<Item = u32>) -> u64 {
        labels
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .fold(0xcbf29ce484222325u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            })
    }

    #[test]
    fn tiny_pangaea_setup_publishes_stock_continents() {
        use crate::setup::{GameConfig, MapProfile, new_game};

        let rules = crate::content::stock_ruleset();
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
        let game = new_game(&rules, config).unwrap();
        let geography = &game.systems.geography;
        assert_eq!(
            geography.continent_names,
            [
                (ContinentId(12), "Baltica".into()),
                (ContinentId(14), "Columbia".into()),
            ]
            .into()
        );
        assert_eq!(geography.continents.len(), 920);
        for (id, count) in [(ContinentId(12), 555), (ContinentId(14), 365)] {
            assert_eq!(
                geography.continents.values().filter(|&&c| c == id).count(),
                count
            );
        }

        let labels = game.board.ids().map(|id| {
            crate::geography::continent(&game, id).map_or(u32::MAX, |continent| continent.0)
        });
        assert_eq!(label_hash(labels), 0xb4cc0663753eb4ff);
    }

    #[test]
    fn allocation_orders_areas_by_ratio_and_uses_strict_cutoff() {
        let make_areas = |sizes: &[usize]| {
            sizes
                .iter()
                .map(|&size| Area {
                    impassable: false,
                    plots: vec![PlotId(0); size],
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(allocate(&make_areas(&[100, 50]), 3), [(1, 1), (0, 2)]);
        assert_eq!(allocate(&make_areas(&[50, 50, 50]), 2), [(0, 1), (1, 1)]);
        assert_eq!(
            allocate(&make_areas(&[50, 40, 15, 15, 15]), 3),
            [(1, 1), (0, 2)]
        );
        assert_eq!(allocate(&make_areas(&[1; 6]), 2), [(0, 3)]);
        assert_eq!(allocate(&make_areas(&[1; 12]), 2), [(0, 3)]);
        assert!(allocate(&[], 2).is_empty());
    }

    #[test]
    fn areas_use_horizontal_wrap_and_keep_mountains_separate() {
        let board = board_from_rows(&["..^^~~~~.."], true);
        let (areas, area_at) = land_areas(&board);
        assert_eq!(areas.len(), 2);
        assert_eq!(areas[0].plots.len(), 4);
        assert!(!areas[0].impassable);
        assert_eq!(areas[1].plots.len(), 2);
        assert!(areas[1].impassable);
        assert_eq!(
            area_at,
            [
                Some(0),
                Some(0),
                Some(1),
                Some(1),
                None,
                None,
                None,
                None,
                Some(0),
                Some(0)
            ]
        );
    }

    #[test]
    fn eight_plot_corridor_uses_fifo_ties_and_shuffled_name_order() {
        let board = board_from_rows(&["~~~~~~~~~~........~~~~~~~~~~"], false);
        let mut rng = Rng::stock_gameplay(10);
        let stamps = stamp(&board, MapSize::Tiny, &mut rng);
        assert_eq!(stamps.len(), 2);
        assert_eq!(stamps[0].plots, (13..18).map(PlotId).collect::<Vec<_>>());
        assert_eq!(stamps[1].plots, (10..13).map(PlotId).collect::<Vec<_>>());
        assert_eq!(
            (stamps[0].id, stamps[0].name),
            (ContinentId(24), "Laurentia")
        );
        assert_eq!(
            (stamps[1].id, stamps[1].name),
            (ContinentId(19), "Kalaharia")
        );
        assert_eq!(rng.state, 0x062f6a09);
    }

    #[test]
    fn flood_keeps_wrapped_raw_coordinates_and_stops_on_repeated_seed() {
        let corridor = board_from_rows(&["......~~~~.."], true);
        let (areas, area_at) = land_areas(&corridor);
        assert_eq!(areas.len(), 1);
        let permitted = permitted_plots(corridor.geometry(), &area_at, 0);
        assert_eq!(
            select_seeds(corridor.geometry(), &permitted, 2).unwrap(),
            [Hex { q: 13, r: 0 }, Hex { q: 3, r: 0 }]
        );

        let strip = board_from_rows(&["........", "~~~~~~~~", "~~~~~~~~"], false);
        let stamps = stamp(&strip, MapSize::Tiny, &mut Rng::stock_gameplay(10));
        assert_eq!(stamps.len(), 1);
        assert_eq!(stamps[0].plots, (0..8).map(PlotId).collect::<Vec<_>>());
    }

    #[test]
    fn seed_selection_requires_connected_mask_and_a_valid_boundary() {
        let geometry = HexGeometry::new(4, 1, false).unwrap();
        assert!(select_seeds(geometry, &[true, false, false, true], 2).is_none());
        assert!(select_seeds(geometry, &[true; 4], 2).is_none());
        assert!(select_seeds(geometry, &[false; 4], 2).is_none());
    }

    #[test]
    fn secondary_centroid_and_final_fill_use_different_source_order() {
        let board = board_from_rows(&[".~~...~~."], true);
        let (areas, _) = land_areas(&board);
        // The source at plot 8 has the earlier name, even though plot 0 comes first.
        let mut labels = vec![None; 9];
        labels[0] = Some(1);
        labels[8] = Some(0);
        fill_secondary(&board, &areas, &[(0, 1)], &mut labels);
        assert_eq!(&labels[3..6], &[Some(0); 3]);
        fill_land_and_lakes(&board, &mut labels);
        assert_eq!(
            labels,
            [
                Some(1),
                Some(1),
                Some(0),
                Some(0),
                Some(0),
                Some(0),
                Some(0),
                Some(0),
                Some(0)
            ]
        );
    }

    #[test]
    fn padding_uses_original_area_neighbors_and_excludes_water() {
        let board = board_from_rows(
            &["........", ".^^..^..", "........", "..~.....", "........"],
            false,
        );
        let (_, area_at) = land_areas(&board);
        let mask = permitted_plots(board.geometry(), &area_at, 0);
        assert!(mask[9] && mask[10] && mask[13]);
        assert!(!mask[26]);

        let board = board_from_rows(&[".....", ".^^^.", "....."], false);
        let (_, area_at) = land_areas(&board);
        let mask = permitted_plots(board.geometry(), &area_at, 0);
        assert_eq!(&mask[6..9], &[true, false, true]);
    }

    #[test]
    fn final_fill_uses_global_plot_order_on_a_tie() {
        let board = board_from_rows(&[".^."], false);
        let mut labels = [Some(1), None, Some(0)];
        fill_land_and_lakes(&board, &mut labels);
        assert_eq!(labels, [Some(1), Some(1), Some(0)]);
    }

    #[test]
    fn empty_one_slot_area_uses_no_name() {
        let board = board_from_rows(&["^^^^^~...."], false);
        let stamps = stamp(&board, MapSize::Tiny, &mut Rng::stock_gameplay(10));
        assert_eq!(stamps.len(), 1);
        assert_eq!(stamps[0].id, ContinentId(24));
        assert_eq!(stamps[0].plots, (0..10).map(PlotId).collect::<Vec<_>>());
    }

    #[test]
    fn output_keeps_mountains_and_lakes_and_excludes_open_water() {
        let board = board_from_rows(&["..^..~~~.~~~~~~~~~~"], false);
        let stamps = stamp(&board, MapSize::Duel, &mut Rng::stock_gameplay(10));
        assert_eq!(stamps.len(), 1);
        assert_eq!(stamps[0].plots, (0..9).map(PlotId).collect::<Vec<_>>());
    }
}
