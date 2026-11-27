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
        Some(Feature::Reef) => kind.as_str() == "fish",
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
    use crate::{
        geography::NaturalWonder,
        ids::CityId,
        rules::{ResourceClass, Ruleset},
        setup::{MapProfile, Resources, StartPosition},
    };

    #[test]
    fn sea_bonus_admission_uses_live_feature_or_bare_coast_and_local_exclusions() {
        let mut board = Board::new(6, 6, true, Plot::default());
        let plot = PlotId(14);
        let neighbor = PlotId(15);
        let mut wonders = BTreeMap::new();
        let mut starts = BTreeSet::new();
        let crabs = ResourceKind::from("crabs");
        let fish = ResourceKind::from("fish");
        let allows = |board: &Board, kind: &ResourceKind, wonders: &_, starts: &_| {
            eligible_plot(board, plot, wonders, starts).is_some_and(|tile| accepts(kind, tile))
        };

        let tile = board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Coast;
        tile.river = true;
        board.get_mut(neighbor).unwrap().feature = Some(Feature::Ice);
        assert!(allows(&board, &crabs, &wonders, &starts));
        assert!(allows(&board, &fish, &wonders, &starts));
        let tile = board.get_mut(plot).unwrap();
        tile.feature = Some(Feature::Ice);
        assert!(!allows(&board, &fish, &wonders, &starts));
        let tile = board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Ocean;
        tile.feature = Some(Feature::Reef);
        assert!(allows(&board, &fish, &wonders, &starts));
        assert!(!allows(&board, &crabs, &wonders, &starts));
        board.get_mut(plot).unwrap().feature = None;
        assert!(!allows(&board, &fish, &wonders, &starts));

        for tile in &mut board.plots {
            tile.terrain = Terrain::Coast;
        }
        assert!(allows(&board, &fish, &wonders, &starts));
        starts.insert(plot);
        assert!(!allows(&board, &fish, &wonders, &starts));
        starts.clear();
        board.get_mut(plot).unwrap().city = Some(CityId(0));
        assert!(!allows(&board, &fish, &wonders, &starts));
        let tile = board.get_mut(plot).unwrap();
        tile.city = None;
        tile.resource = Some("oil".into());
        assert!(!allows(&board, &fish, &wonders, &starts));
        board.get_mut(plot).unwrap().resource = None;

        wonders.insert(
            WonderId(0),
            WonderInstance {
                kind: NaturalWonder::TorresDelPaine,
                tiles: BTreeSet::from([neighbor]),
            },
        );
        assert!(!allows(&board, &fish, &wonders, &starts));
        let wonder = wonders.get_mut(&WonderId(0)).unwrap();
        wonder.kind = NaturalWonder::CraterLake;
        assert!(allows(&board, &fish, &wonders, &starts));
        wonders.get_mut(&WonderId(0)).unwrap().tiles.insert(plot);
        assert!(!allows(&board, &fish, &wonders, &starts));
    }

    #[test]
    fn scores_eligible_plots_even_when_both_quotas_floor_to_zero() {
        let mut board = Board::new(6, 6, true, Plot::default());
        board.get_mut(PlotId(14)).unwrap().terrain = Terrain::Coast;
        board.get_mut(PlotId(15)).unwrap().feature = Some(Feature::Reef);
        let mut rng = Rng::stock_gameplay(7);
        let budgets = StockResourceBudgets::new(
            Resources::Standard,
            MapProfile::Pangaea,
            StartPosition::Standard,
            &mut rng,
        );
        let mut expected = rng.clone();
        for bound in [2, 1, 100, 100, 100] {
            expected.native_below(bound);
        }
        assert!(
            place(
                &mut board,
                &BTreeMap::new(),
                &BTreeSet::new(),
                &budgets,
                &mut rng
            )
            .is_empty()
        );
        assert_eq!(rng, expected);
    }

    #[test]
    fn fish_first_retains_the_shared_quota_and_removes_candidates_for_crabs() {
        let mut board = Board::new(
            6,
            6,
            true,
            Plot {
                terrain: Terrain::Coast,
                ..Plot::default()
            },
        );
        let mut rng = Rng::stock_gameplay(7);
        let budgets = StockResourceBudgets::new(
            Resources::Standard,
            MapProfile::Pangaea,
            StartPosition::Standard,
            &mut rng,
        );
        let mut expected = rng.clone();
        assert_eq!([expected.native_below(2), expected.native_below(1)], [1, 0]);
        for _ in 0..36 + 32 {
            expected.native_below(100);
        }
        let placed = place(
            &mut board,
            &BTreeMap::new(),
            &BTreeSet::new(),
            &budgets,
            &mut rng,
        );
        assert_eq!(placed.len(), 7);
        assert!(placed[..4].iter().all(|(_, kind)| kind.as_str() == "fish"));
        assert!(placed[4..].iter().all(|(_, kind)| kind.as_str() == "crabs"));
        assert_eq!(rng, expected);
    }

    #[test]
    fn cleanup_removes_live_bonus_clusters_in_column_order() {
        let mut board = Board::new(8, 6, false, Plot::default());
        for (kind, plots) in [
            ("wheat", [2, 9, 10]),
            ("oil", [6, 13, 14]),
            ("pearls", [26, 33, 34]),
            ("unclassified", [30, 37, 38]),
        ] {
            for plot in plots {
                board.get_mut(PlotId(plot)).unwrap().resource = Some(kind.into());
            }
        }
        // Plot 9 precedes plots 2 and 10 in column order. After removing it,
        // each surviving Wheat has only one Wheat neighbor.
        assert_eq!(remove_duplicates(&mut board), [(PlotId(9), "wheat".into())]);
        assert_eq!(
            board
                .plots
                .iter()
                .filter(|tile| tile.resource.is_some())
                .count(),
            11
        );
        assert!(remove_duplicates(&mut board).is_empty());
    }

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
                .all(|(_, kind)| kind.as_str() == "crabs")
        );
        assert!(placed[19..].iter().all(|(_, kind)| kind.as_str() == "fish"));
        assert_eq!(rng, expected);
        assert_eq!(rng.state, 0xd05d_8115);
        assert_eq!(
            hash(placed.iter().flat_map(|(plot, kind)| {
                let raw_index = match kind.as_str() {
                    "crabs" => 3,
                    "fish" => 5,
                    _ => unreachable!(),
                };
                plot.0.to_le_bytes().into_iter().chain([raw_index])
            })),
            0xfab4_5a1e_6b25_7f96
        );

        assert_eq!(
            remove_duplicates(&mut board),
            [
                (PlotId(799), "fish".into()),
                (PlotId(843), "fish".into()),
                (PlotId(806), "rice".into()),
                (PlotId(686), "wheat".into()),
                (PlotId(740), "wheat".into()),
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
                    .filter(|(_, kind)| rules.resources[kind.as_str()].class == class)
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
