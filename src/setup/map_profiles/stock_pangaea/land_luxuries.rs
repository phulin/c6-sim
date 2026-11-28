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
        }) || (*resource == ResourceKind::Amber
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

    let resource = *kind;
    if let Some(feature) = plot.feature {
        return match feature {
            Woods => matches!(
                resource,
                ResourceKind::Dyes
                    | ResourceKind::Furs
                    | ResourceKind::Ivory
                    | ResourceKind::Silk
                    | ResourceKind::Spices
                    | ResourceKind::Tobacco
                    | ResourceKind::Truffles
                    | ResourceKind::Wine
                    | ResourceKind::Amber
            ),
            Rainforest => matches!(
                resource,
                ResourceKind::Cocoa
                    | ResourceKind::Coffee
                    | ResourceKind::Diamonds
                    | ResourceKind::Dyes
                    | ResourceKind::Ivory
                    | ResourceKind::Spices
                    | ResourceKind::Tobacco
                    | ResourceKind::Truffles
                    | ResourceKind::Amber
            ),
            Floodplains => matches!(resource, ResourceKind::Cotton | ResourceKind::Sugar),
            Marsh => matches!(resource, ResourceKind::Sugar | ResourceKind::Truffles),
            _ => false,
        };
    }

    let ground = (plot.terrain, plot.hills);
    match resource {
        ResourceKind::Citrus
        | ResourceKind::Cotton
        | ResourceKind::Tobacco
        | ResourceKind::Wine => matches!(ground, (Grassland | Plains, false)),
        ResourceKind::Coffee | ResourceKind::Olives => ground == (Grassland, false),
        ResourceKind::Diamonds => matches!(ground, (Desert | Grassland | Plains | Tundra, true)),
        ResourceKind::Furs => ground == (Tundra, false),
        ResourceKind::Gypsum => matches!(ground, (Plains, _) | (Desert | Tundra, true)),
        ResourceKind::Incense => matches!(ground, (Desert | Plains, false)),
        ResourceKind::Ivory => matches!(ground, (Plains, _) | (Desert, false)),
        ResourceKind::Jade => matches!(ground, (Grassland | Plains | Tundra, false)),
        ResourceKind::Marble => matches!(ground, (Grassland, _) | (Plains, true)),
        ResourceKind::Mercury => ground == (Plains, false),
        ResourceKind::Salt => matches!(ground, (Desert | Plains | Tundra, false)),
        ResourceKind::Silver => matches!(ground, (Desert | Tundra, _)),
        ResourceKind::Tea => plot.terrain == Grassland,
        ResourceKind::Amber => ground == (Coast, false),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geography::ContinentId,
        setup::MapProfile,
    };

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
        let kinds = [
            ResourceKind::Olives,
            ResourceKind::Spices,
            ResourceKind::Cocoa,
            ResourceKind::Silver,
        ];
        for (block, kind) in placed.chunks_exact(6).zip(kinds) {
            assert!(block.iter().all(|(plot, resource)| {
                *resource == kind && board.get(*plot).unwrap().resource.as_ref() == Some(resource)
            }));
        }
        assert_eq!(rng.state, 0xfb2c_6478);

        let hash = |placements: &[(PlotId, ResourceKind)]| {
            placements
                .iter()
                .flat_map(|(plot, kind)| {
                    let ordinal = kinds.iter().position(|&key| *kind == key).unwrap() as u8;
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
