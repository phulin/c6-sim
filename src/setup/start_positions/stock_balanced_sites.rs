use super::stock_candidates::{StockMajorStartCandidates, axial_scan};
use crate::model::ResourceKind;
use crate::{
    geography::{ContinentStamp, WonderId, WonderInstance},
    hex::Board,
    ids::PlotId,
    rng::Rng,
    rules::Ruleset,
    setup::map_profiles::can_place_start_resource,
};
use std::collections::BTreeMap;

// Resource table order in the stock Gathering Storm catalog.
const RESOURCE_ORDER: &[ResourceKind] = &[
    ResourceKind::Bananas,
    ResourceKind::Cattle,
    ResourceKind::Copper,
    ResourceKind::Crabs,
    ResourceKind::Deer,
    ResourceKind::Fish,
    ResourceKind::Rice,
    ResourceKind::Sheep,
    ResourceKind::Stone,
    ResourceKind::Wheat,
    ResourceKind::Citrus,
    ResourceKind::Cocoa,
    ResourceKind::Coffee,
    ResourceKind::Cotton,
    ResourceKind::Diamonds,
    ResourceKind::Dyes,
    ResourceKind::Furs,
    ResourceKind::Gypsum,
    ResourceKind::Incense,
    ResourceKind::Ivory,
    ResourceKind::Jade,
    ResourceKind::Marble,
    ResourceKind::Mercury,
    ResourceKind::Pearls,
    ResourceKind::Salt,
    ResourceKind::Silk,
    ResourceKind::Silver,
    ResourceKind::Spices,
    ResourceKind::Sugar,
    ResourceKind::Tea,
    ResourceKind::Tobacco,
    ResourceKind::Truffles,
    ResourceKind::Whales,
    ResourceKind::Wine,
    ResourceKind::Jeans,
    ResourceKind::Perfume,
    ResourceKind::Cosmetics,
    ResourceKind::Toys,
    ResourceKind::Cinnamon,
    ResourceKind::Cloves,
    ResourceKind::Aluminum,
    ResourceKind::Coal,
    ResourceKind::Horses,
    ResourceKind::Iron,
    ResourceKind::Niter,
    ResourceKind::Oil,
    ResourceKind::Uranium,
    ResourceKind::Amber,
    ResourceKind::Olives,
    ResourceKind::Turtles,
];

const STOCK_BONUS_COUNT: usize = 10;
// The stock lookup adds each bonus once for every TypeTags row whose Type
// names any resource, irrespective of the row's actual category.
const RESOURCE_TYPE_TAG_ROWS: usize = 89;

pub(super) fn augment(
    board: &mut Board,
    rules: &Ruleset,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    continent_stamps: &[ContinentStamp],
    sites: &[PlotId],
    rng: &mut Rng,
) {
    for &site in sites {
        remove_first_resource(board, site);
        // Ancient Era checks Horses and Iron. The stock presence scan compares
        // different kinds of resource identifiers, so both placement attempts run.
        for kind in [ResourceKind::Horses, ResourceKind::Iron] {
            let center = board.hex(site).unwrap();
            let geometry = board.geometry();
            let plots = axial_scan(geometry, center, 2).chain(axial_scan(geometry, center, 3));
            place_resource(board, wonders, site, plots, kind);
        }
    }

    for &site in sites {
        let candidates = StockMajorStartCandidates {
            board,
            rules,
            wonders,
        };
        let mut fertility = candidates.fertility(site, None).unwrap();
        if fertility < 75 {
            continue;
        }
        if is_continent_divide(board, continent_stamps, site) {
            fertility = fertility.saturating_sub(250);
        }
        // Away from a continent divide the luxury attempt has no candidates,
        // because the stock lookup again compares different identifier kinds.
        while fertility >= 75 && place_bonus(board, wonders, site, rng) {
            fertility -= 75;
        }
    }
}

fn remove_first_resource(board: &mut Board, site: PlotId) {
    let center = board.hex(site).unwrap();
    let nearby = axial_scan(board.geometry(), center, 3);
    let first = RESOURCE_ORDER.iter().find_map(|&resource| {
        nearby
            .clone()
            .find(|&plot| board.get(plot).unwrap().resource == Some(resource))
    });
    if let Some(plot) = first {
        board.get_mut(plot).unwrap().resource = None;
    }
}

fn is_continent_divide(board: &Board, stamps: &[ContinentStamp], site: PlotId) -> bool {
    let center = board.hex(site).unwrap();
    let mut continents = axial_scan(board.geometry(), center, 4).map(|plot| {
        stamps
            .iter()
            .find(|stamp| stamp.plots.contains(&plot))
            .map(|stamp| stamp.id)
    });
    let first = continents.next().unwrap();
    continents.any(|continent| continent != first)
}

fn place_bonus(
    board: &mut Board,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    site: PlotId,
    rng: &mut Rng,
) -> bool {
    let mut remaining: Vec<_> = RESOURCE_ORDER[..STOCK_BONUS_COUNT]
        .iter()
        .copied()
        .flat_map(|kind| std::iter::repeat_n(kind, RESOURCE_TYPE_TAG_ROWS))
        .collect();
    let shuffled: Vec<_> = (0..remaining.len())
        .map(|_| {
            let picked = rng.native_below(remaining.len() as u16) as usize;
            remaining.remove(picked)
        })
        .collect();
    let center = board.hex(site).unwrap();
    let plots = axial_scan(board.geometry(), center, 2);
    shuffled
        .into_iter()
        .any(|kind| place_resource(board, wonders, site, plots.clone(), kind))
}

fn place_resource(
    board: &mut Board,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    site: PlotId,
    mut plots: impl Iterator<Item = PlotId>,
    kind: ResourceKind,
) -> bool {
    let Some(plot) =
        plots.find(|&plot| plot != site && can_place_start_resource(board, wonders, plot, &kind))
    else {
        return false;
    };
    board.get_mut(plot).unwrap().resource = Some(kind);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Plot, Terrain};

    #[test]
    fn bonus_shuffles_every_tag_row_before_trying_radius_two() {
        let mut board = Board::new(
            12,
            12,
            true,
            Plot {
                terrain: Terrain::Coast,
                ..Default::default()
            },
        );
        let site = PlotId(78);
        let first = axial_scan(board.geometry(), board.hex(site).unwrap(), 2)
            .next()
            .unwrap();
        let mut rng = Rng::stock_gameplay(7);
        assert!(place_bonus(&mut board, &BTreeMap::new(), site, &mut rng));
        assert_eq!(rng, Rng::stock_gameplay(0x80c5d925));
        assert_eq!(
            board.get(first).unwrap().resource,
            Some(ResourceKind::Crabs)
        );
    }
}
