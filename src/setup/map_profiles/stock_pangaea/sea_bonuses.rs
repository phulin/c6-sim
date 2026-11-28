use super::{ResourcePlacements, record_resource_placement};
use super::{
    columns,
    land_bonuses::{bonus_score, eligible_plot},
    natural_wonders::{Ranked, rank},
};
use crate::{
    geography::{WonderId, WonderInstance},
    hex::Board,
    ids::PlotId,
    model::{Feature, Plot, ResourceKind, Terrain},
    rng::Rng,
    setup::resource_options::stock_budgets::{ResourcePass, StockResourceBudgets},
};
use std::collections::{BTreeMap, BTreeSet};

/// Run after Land Bonuses, while every deposit carries one unit.
pub(super) fn place(
    board: &mut Board,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    starts: &BTreeSet<PlotId>,
    budgets: &StockResourceBudgets,
    rng: &mut Rng,
) -> ResourcePlacements {
    let eligible_plots = count_candidates(board, wonders, starts);
    let mut remaining: Vec<_> = budgets.sea_bonus(eligible_plots).collect();
    // The type rank looks up counts at raw indices 1 and 2, which are zero for
    // this catalog. Process types in their stable-removal shuffle order.
    let quotas: Vec<_> = (0..remaining.len())
        .map(|_| {
            let index = rng.native_below(remaining.len() as u16) as usize;
            remaining.remove(index)
        })
        .collect();
    let mut placed = ResourcePlacements::default();
    for quota in quotas {
        let candidates = rank_candidates(board, &quota.resource, wonders, starts, rng);
        for candidate in candidates.into_iter().take(quota.plots) {
            let plot = candidate.value;
            board.get_mut(plot).unwrap().resource = Some(quota.resource.clone());
            record_resource_placement(&mut placed, plot, &quota.resource);
        }
    }
    placed
}

fn count_candidates(
    board: &Board,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    starts: &BTreeSet<PlotId>,
) -> usize {
    let kinds: Vec<_> = ResourcePass::SeaBonus
        .catalog()
        .iter()
        .map(|resource| resource.kind())
        .collect();
    board
        .ids()
        .filter_map(|plot| eligible_plot(board, plot, wonders, starts))
        .filter(|tile| kinds.iter().any(|kind| accepts(kind, tile)))
        .count()
}

fn rank_candidates(
    board: &Board,
    kind: &ResourceKind,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    starts: &BTreeSet<PlotId>,
    rng: &mut Rng,
) -> Vec<Ranked<PlotId>> {
    let mut candidates = Vec::new();
    let mut neighbors = [PlotId(0); 6];
    for (_, _, index) in columns(board.width as usize, board.height as usize) {
        let plot = PlotId(index as u32);
        if !eligible_plot(board, plot, wonders, starts).is_some_and(|tile| accepts(kind, tile)) {
            continue;
        }
        let adjacent_quantity = board
            .neighbors_into(plot, &mut neighbors)
            .iter()
            .filter(|&&neighbor| board.get(neighbor).unwrap().resource.is_some())
            .count() as u32;
        candidates.push(Ranked {
            value: plot,
            score: bonus_score(adjacent_quantity, rng.native_below(100)),
        });
    }
    rank(&mut candidates);
    candidates
}

pub(super) fn accepts(kind: &ResourceKind, tile: &Plot) -> bool {
    match tile.feature {
        None => tile.terrain == Terrain::Coast,
        Some(Feature::Reef) => *kind == ResourceKind::Fish,
        _ => false,
    }
}

/// Remove crowded Bonus deposits after all six placement passes have run.
pub(super) fn remove_duplicates(board: &mut Board) -> ResourcePlacements {
    let bonus_kinds: Vec<_> = [ResourcePass::LandBonus, ResourcePass::SeaBonus]
        .into_iter()
        .flat_map(ResourcePass::catalog)
        .map(|resource| resource.kind())
        .collect();
    let mut removed = ResourcePlacements::default();
    let mut neighbors = [PlotId(0); 6];
    for (_, _, index) in columns(board.width as usize, board.height as usize) {
        let plot = PlotId(index as u32);
        let Some(kind) = board.get(plot).unwrap().resource.as_ref() else {
            continue;
        };
        if bonus_kinds.contains(kind)
            && board
                .neighbors_into(plot, &mut neighbors)
                .iter()
                .filter(|&&neighbor| board.get(neighbor).unwrap().resource.as_ref() == Some(kind))
                .take(2)
                .count()
                == 2
        {
            record_resource_placement(&mut removed, plot, kind);
            board.get_mut(plot).unwrap().resource = None;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{ResourceClass, Ruleset};

    #[test]
    fn wet_duel_matches_stock_sea_bonus_setters_and_final_resources() {
        use super::super::land_bonuses::tests::{
            WetDuelSeaBonusEntry, wet_duel_at_sea_bonus_entry,
        };

        let WetDuelSeaBonusEntry {
            mut board,
            wonders,
            budgets,
            mut rng,
            ..
        } = wet_duel_at_sea_bonus_entry();
        let starts = BTreeSet::new();
        assert_eq!(count_candidates(&board, &wonders, &starts), 210);
        assert_eq!(rng.state, 0x9a63_0820);
        let mut expected = rng.clone();
        assert_eq!([expected.native_below(2), expected.native_below(1)], [0, 0]);
        for _ in 0..196 + 191 {
            expected.native_below(100);
        }

        let placed = place(&mut board, &wonders, &starts, &budgets, &mut rng);
        assert_eq!(placed.len(), 45);
        assert!(
            placed[..19]
                .iter()
                .all(|(_, kind)| *kind == ResourceKind::Crabs)
        );
        assert!(
            placed[19..]
                .iter()
                .all(|(_, kind)| *kind == ResourceKind::Fish)
        );
        assert_eq!(rng, expected);
        assert_eq!(rng.state, 0xd05d_8115);
        assert_eq!(
            hash(placed.iter().flat_map(|(plot, kind)| {
                let raw_index = match *kind {
                    ResourceKind::Crabs => 3,
                    ResourceKind::Fish => 5,
                    _ => unreachable!(),
                };
                plot.0.to_le_bytes().into_iter().chain([raw_index])
            })),
            0xfab4_5a1e_6b25_7f96
        );

        assert_eq!(
            remove_duplicates(&mut board),
            [
                (PlotId(799), ResourceKind::Fish),
                (PlotId(843), ResourceKind::Fish),
                (PlotId(806), ResourceKind::Rice),
                (PlotId(686), ResourceKind::Wheat),
                (PlotId(740), ResourceKind::Wheat),
            ]
        );
        let resources: Vec<_> = board
            .ids()
            .filter_map(|id| {
                board
                    .get(id)
                    .unwrap()
                    .resource
                    .as_ref()
                    .map(|kind| (id, kind))
            })
            .collect();
        assert_eq!(resources.len(), 156);
        let rules = Ruleset::stock();
        for (class, count) in [
            (ResourceClass::Bonus, 98),
            (ResourceClass::Luxury, 30),
            (ResourceClass::Strategic, 28),
        ] {
            assert_eq!(
                resources
                    .iter()
                    .filter(|(_, kind)| rules.resources[**kind].class == class)
                    .count(),
                count
            );
        }
        assert_eq!(
            hash(resources.iter().flat_map(|(plot, kind)| {
                plot.0
                    .to_le_bytes()
                    .into_iter()
                    .chain(b"RESOURCE_".iter().copied())
                    .chain(kind.as_str().bytes().map(|byte| byte.to_ascii_uppercase()))
                    .chain([0])
            })),
            0x9d66_e9b6_0ebe_7daf
        );
    }

    fn hash(bytes: impl IntoIterator<Item = u8>) -> u64 {
        bytes.into_iter().fold(0xcbf29ce484222325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        })
    }
}
