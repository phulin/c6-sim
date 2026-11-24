use super::columns;
use super::{ResourcePlacements, record_resource_placement};
use crate::{
    geography::{
        WonderId, WonderInstance, lake_from_water_knowledge, wonder_allows_generated_resource,
    },
    hex::Board,
    ids::PlotId,
    model::{Feature, ResourceKind, Terrain},
    query::is_water,
    rng::Rng,
    setup::resource_options::stock_budgets::{
        SeaPlacementPass, SeaResourceBand, SeaResourceSlots, StockResourceBudgets,
    },
};
use std::collections::{BTreeMap, BTreeSet};

/// Run immediately after Land Luxuries, while every existing deposit has quantity one.
pub(super) fn place(
    board: &mut Board,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    starts: &BTreeSet<PlotId>,
    budgets: &StockResourceBudgets,
    slots: SeaResourceSlots,
    rng: &mut Rng,
) -> ResourcePlacements {
    place_banded(
        SeaPlacementPass::Luxury,
        board,
        wonders,
        starts,
        budgets,
        slots,
        rng,
    )
}

/// Run immediately after Land Strategics, while every existing deposit has quantity one.
pub(super) fn place_strategics(
    board: &mut Board,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    starts: &BTreeSet<PlotId>,
    budgets: &StockResourceBudgets,
    slots: SeaResourceSlots,
    rng: &mut Rng,
) -> ResourcePlacements {
    place_banded(
        SeaPlacementPass::Strategic,
        board,
        wonders,
        starts,
        budgets,
        slots,
        rng,
    )
}

fn place_banded(
    pass: SeaPlacementPass,
    board: &mut Board,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    starts: &BTreeSet<PlotId>,
    budgets: &StockResourceBudgets,
    slots: SeaResourceSlots,
    rng: &mut Rng,
) -> ResourcePlacements {
    let mut remaining = pass.catalog().to_vec();
    let mut catalog = Vec::with_capacity(remaining.len());
    while !remaining.is_empty() {
        let index = rng.native_below(remaining.len() as u16) as usize;
        catalog.push(remaining.remove(index));
    }

    let mut placements = ResourcePlacements::default();
    let Some(base) = budgets.sea_occurrence(pass, count_coast(board), slots) else {
        return placements;
    };
    let bound = (15.0 * base + 300.0) as u16;
    let threshold = 85.0 + 5.0 * base;
    let adjacency_factor = budgets.sea_adjacency_factor(pass);
    let slots = pass.slots(slots);
    let mut preserve_head = !slots.is_multiple_of(2);
    let (width, height) = (board.width as usize, board.height as usize);
    let mut buffer = [PlotId(0); 6];
    for band in SeaResourceBand::ORDER {
        for index in 0..SeaResourceSlots::per_band(slots) {
            let Some(resource) = catalog.get(index).copied() else {
                return placements;
            };
            let kind = resource.kind();
            let frequency = pass.frequency_multiplier(resource);
            let occurrence = base * frequency;
            let mut placed = 0;
            for (_, row, plot) in columns(width, height) {
                if f64::from(placed) > occurrence {
                    break;
                }
                if !band.contains_row(row as u32, board.height) {
                    continue;
                }
                let plot = PlotId(plot as u32);
                let neighbors = board.neighbors_into(plot, &mut buffer);
                if !eligible(board, plot, neighbors, &kind, wonders, starts) {
                    continue;
                }
                let roll = f64::from(rng.native_below(bound));
                // Incoming and newly placed deposits each have quantity one.
                let adjacent_quantity = neighbors
                    .iter()
                    .filter(|&&neighbor| board.get(neighbor).unwrap().resource.is_some())
                    .count();
                let divisor = (1 + adjacent_quantity) as f64 * adjacency_factor;
                let score = roll / divisor;
                if score * frequency >= threshold {
                    board.get_mut(plot).unwrap().resource = Some(kind.clone());
                    record_resource_placement(&mut placements, plot, &kind);
                    if placed == 0 && !std::mem::take(&mut preserve_head) {
                        catalog.remove(0);
                    }
                    placed += 1;
                }
            }
        }
    }
    placements
}

fn count_coast(board: &Board) -> usize {
    let mut buffer = [PlotId(0); 6];
    board
        .ids()
        .filter(|&plot| {
            board.get(plot).unwrap().terrain == Terrain::Coast
                && !adjacent_ice(board, board.neighbors_into(plot, &mut buffer))
        })
        .count()
}

fn adjacent_ice(board: &Board, neighbors: &[PlotId]) -> bool {
    neighbors
        .iter()
        .any(|&neighbor| board.get(neighbor).unwrap().feature == Some(Feature::Ice))
}

fn eligible(
    board: &Board,
    plot: PlotId,
    neighbors: &[PlotId],
    resource: &ResourceKind,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    starts: &BTreeSet<PlotId>,
) -> bool {
    let tile = board.get(plot).unwrap();
    if !is_water(tile)
        || tile.resource.is_some()
        || tile.city.is_some()
        || starts.contains(&plot)
        || adjacent_ice(board, neighbors)
        || !wonder_allows_generated_resource(wonders, board, plot)
    {
        return false;
    }
    let bare_coast = tile.terrain == Terrain::Coast && tile.feature.is_none();
    match resource.as_str() {
        "pearls" | "oil" => bare_coast,
        "whales" => {
            bare_coast
                && lake_from_water_knowledge(board.geometry(), plot, |id| {
                    Some(is_water(board.get(id).unwrap()))
                }) == Some(false)
        }
        "amber" => {
            (bare_coast || matches!(tile.feature, Some(Feature::Woods | Feature::Rainforest)))
                && neighbors
                    .iter()
                    .any(|&neighbor| !is_water(board.get(neighbor).unwrap()))
        }
        "turtles" => tile.feature == Some(Feature::Reef),
        _ => unreachable!("unknown stock sea luxury or strategic"),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{
        geography::{ContinentStamp, NaturalWonder},
        ids::CityId,
        model::{MapSize, Plot},
        setup::{GameConfig, MapProfile, Rainfall, Resources, StartPosition},
    };

    fn board(terrain: Terrain) -> Board {
        Board::new(
            6,
            10,
            true,
            Plot {
                terrain,
                ..Plot::default()
            },
        )
    }

    fn slots(luxury: usize) -> SeaResourceSlots {
        SeaResourceSlots {
            luxury,
            strategic: 0,
        }
    }

    fn budgets(setting: Resources) -> StockResourceBudgets {
        StockResourceBudgets::new(
            setting,
            MapProfile::Pangaea,
            StartPosition::Standard,
            &mut Rng::stock_gameplay(0),
        )
    }

    fn placements(
        board: &mut Board,
        luxury_slots: usize,
        setting: Resources,
        rng: &mut Rng,
    ) -> Vec<(PlotId, ResourceKind)> {
        place(
            board,
            &BTreeMap::new(),
            &BTreeSet::new(),
            &budgets(setting),
            slots(luxury_slots),
            rng,
        )
    }

    fn reef(board: &mut Board, plot: u32) {
        board.get_mut(PlotId(plot)).unwrap().feature = Some(Feature::Reef);
    }

    fn assert_draw_count(rng: Rng, seed: u64, draws: usize) {
        let mut expected = Rng::stock_gameplay(seed);
        for _ in 0..draws {
            expected.next_u64();
        }
        assert_eq!(rng, expected);
    }

    #[test]
    fn shuffles_the_whole_catalog_even_with_no_slots() {
        let mut rng = Rng::stock_gameplay(7);
        let mut board = board(Terrain::Coast);
        assert!(placements(&mut board, 0, Resources::Standard, &mut rng).is_empty());
        assert_draw_count(rng, 7, 4);
        let mut rng = Rng::stock_gameplay(7);
        assert!(
            place_strategics(
                &mut board,
                &BTreeMap::new(),
                &BTreeSet::new(),
                &budgets(Resources::Standard),
                slots(1),
                &mut rng,
            )
            .is_empty()
        );
        assert_draw_count(rng, 7, 1);
    }

    #[test]
    fn odd_slots_keep_the_first_successful_type_for_both_bands() {
        let mut rng = Rng::stock_gameplay(7);
        let mut board = board(Terrain::Ocean);
        // This seed shuffles Turtles first. With zero Coast the inclusive
        // limit is one placement per pass, even with multiple eligible Reefs.
        reef(&mut board, 19);
        reef(&mut board, 8);
        reef(&mut board, 25);
        reef(&mut board, 38);
        assert_eq!(
            placements(&mut board, 1, Resources::Standard, &mut rng),
            [
                (PlotId(19), "turtles".into()),
                (PlotId(25), "turtles".into())
            ]
        );
        assert_draw_count(rng, 7, 6);
    }

    #[test]
    fn even_slots_remove_the_head_only_after_a_success() {
        let mut failure = board(Terrain::Ocean);
        reef(&mut failure, 25);
        // A failed polarward pass leaves Turtles at the head for the equatorial pass.
        let mut rng = Rng::stock_gameplay(7);
        assert_eq!(
            placements(&mut failure, 2, Resources::Standard, &mut rng),
            [(PlotId(25), "turtles".into())]
        );
        assert_draw_count(rng, 7, 5);

        reef(&mut failure, 7);
        failure.get_mut(PlotId(28)).unwrap().terrain = Terrain::Coast;
        failure.get_mut(PlotId(25)).unwrap().resource = None;
        let mut rng = Rng::stock_gameplay(7);
        assert_eq!(
            placements(&mut failure, 2, Resources::Abundant, &mut rng),
            [(PlotId(7), "turtles".into()), (PlotId(28), "pearls".into())]
        );
        assert_draw_count(rng, 7, 6);
    }

    #[test]
    fn neighboring_deposits_raise_the_live_score_divisor() {
        let mut board = board(Terrain::Ocean);
        reef(&mut board, 7);
        reef(&mut board, 46);
        board.get_mut(PlotId(6)).unwrap().resource = Some("pearls".into());
        board.get_mut(PlotId(8)).unwrap().resource = Some("amber".into());
        let mut rng = Rng::stock_gameplay(7);
        assert_eq!(
            placements(&mut board, 1, Resources::Standard, &mut rng),
            [(PlotId(46), "turtles".into())]
        );
        assert_draw_count(rng, 7, 6);
    }

    #[test]
    fn coast_budget_counts_occupied_featured_and_offshore_coast() {
        let mut board = board(Terrain::Coast);
        board.get_mut(PlotId(19)).unwrap().feature = Some(Feature::Ice);
        board.get_mut(PlotId(50)).unwrap().resource = Some("pearls".into());
        board.get_mut(PlotId(51)).unwrap().city = Some(CityId(0));
        reef(&mut board, 52);
        board.get_mut(PlotId(53)).unwrap().terrain = Terrain::Ocean;
        // Six Coast neighbors of Ice are excluded. The Ice plot itself counts.
        assert_eq!(count_coast(&board), 53);
    }

    #[test]
    fn native_admission_uses_live_feature_or_bare_terrain_and_local_exclusions() {
        let mut board = board(Terrain::Grassland);
        let plot = PlotId(19);
        let neighbor = PlotId(20);
        board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        let mut wonders = BTreeMap::new();
        let mut starts = BTreeSet::new();
        let allows = |board: &Board, kind: &str, wonders: &_, starts: &_| {
            eligible(
                board,
                plot,
                &board.neighbors(plot),
                &kind.into(),
                wonders,
                starts,
            )
        };
        assert!(allows(&board, "pearls", &wonders, &starts));
        assert!(allows(&board, "oil", &wonders, &starts));
        assert!(!allows(&board, "whales", &wonders, &starts));
        assert!(allows(&board, "amber", &wonders, &starts));
        reef(&mut board, plot.0);
        assert!(allows(&board, "turtles", &wonders, &starts));
        assert!(!allows(&board, "oil", &wonders, &starts));
        assert!(!allows(&board, "pearls", &wonders, &starts));
        assert!(!allows(&board, "amber", &wonders, &starts));
        board.get_mut(plot).unwrap().feature = Some(Feature::Woods);
        assert!(allows(&board, "amber", &wonders, &starts));
        board.get_mut(plot).unwrap().feature = None;
        starts.insert(plot);
        assert!(!allows(&board, "pearls", &wonders, &starts));
        starts.clear();
        board.get_mut(plot).unwrap().city = Some(CityId(0));
        assert!(!allows(&board, "pearls", &wonders, &starts));
        board.get_mut(plot).unwrap().city = None;
        board.get_mut(plot).unwrap().resource = Some("amber".into());
        assert!(!allows(&board, "pearls", &wonders, &starts));
        board.get_mut(plot).unwrap().resource = None;
        board.get_mut(neighbor).unwrap().feature = Some(Feature::Ice);
        assert!(!allows(&board, "pearls", &wonders, &starts));
        board.get_mut(neighbor).unwrap().feature = None;

        wonders.insert(
            WonderId(0),
            WonderInstance {
                kind: NaturalWonder::TorresDelPaine,
                tiles: BTreeSet::from([neighbor]),
            },
        );
        assert!(!allows(&board, "pearls", &wonders, &starts));
        let wonder = wonders.get_mut(&WonderId(0)).unwrap();
        wonder.kind = NaturalWonder::CraterLake;
        assert!(allows(&board, "pearls", &wonders, &starts));
        wonders.get_mut(&WonderId(0)).unwrap().tiles.insert(plot);
        assert!(!allows(&board, "pearls", &wonders, &starts));
        wonders.clear();

        for tile in &mut board.plots {
            tile.terrain = Terrain::Coast;
        }
        assert!(allows(&board, "whales", &wonders, &starts));
        assert!(!allows(&board, "amber", &wonders, &starts));
        board.get_mut(plot).unwrap().terrain = Terrain::Ocean;
        assert!(!allows(&board, "oil", &wonders, &starts));
    }

    pub(in crate::setup::map_profiles::stock_pangaea) struct WetDuelSeaLuxuryEntry {
        pub board: Board,
        pub wonders: BTreeMap<WonderId, WonderInstance>,
        pub stamps: Vec<ContinentStamp>,
        pub budgets: StockResourceBudgets,
        pub rng: Rng,
    }

    pub(in crate::setup::map_profiles::stock_pangaea) fn wet_duel_at_sea_luxury_entry()
    -> WetDuelSeaLuxuryEntry {
        let config = GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            width: 44,
            height: 26,
            seed: 591945,
            map_seed: Some(917431),
            rainfall: Rainfall::Wet,
            start_position: StartPosition::Balanced,
            major_players: 2,
            city_states: 0,
            ..GameConfig::default()
        };
        let mut board = Board::new(config.width, config.height, true, Plot::default());
        let mut rng = Rng::stock_gameplay(config.map_seed.unwrap());
        let generated = super::super::generate(&mut board, &config, None, &mut rng);
        let wonders = generated.geography.unwrap().natural_wonders.unwrap();
        let budgets = StockResourceBudgets::new(
            config.resources,
            config.map_profile,
            config.start_position,
            &mut rng,
        );
        super::super::land_luxuries::place(
            &mut board,
            &generated.continent_stamps,
            &wonders,
            &BTreeSet::new(),
            &budgets,
            &mut rng,
        );
        assert_eq!(rng.state, 0xfb2c_6478);
        WetDuelSeaLuxuryEntry {
            board,
            wonders,
            stamps: generated.continent_stamps,
            budgets,
            rng,
        }
    }

    #[test]
    fn wet_duel_matches_stock_sea_luxury_pass() {
        let WetDuelSeaLuxuryEntry {
            mut board,
            wonders,
            stamps,
            budgets,
            mut rng,
        } = wet_duel_at_sea_luxury_entry();
        assert_eq!(stamps.len(), 1);
        let slots = SeaResourceSlots::for_map(MapProfile::Pangaea, MapSize::Duel).unwrap();
        let base = budgets
            .sea_occurrence(SeaPlacementPass::Luxury, count_coast(&board), slots)
            .unwrap();
        assert_eq!((15.0 * base + 300.0) as u16, 373);
        let mut placed = place(
            &mut board,
            &wonders,
            &BTreeSet::new(),
            &budgets,
            slots,
            &mut rng,
        );
        assert_eq!(rng.state, 0x87b4_597b);
        assert_eq!(placed.len(), 6);
        let [polarward, equatorial] = SeaResourceBand::ORDER;
        for (index, (plot, kind)) in placed.iter().enumerate() {
            assert_eq!(kind.as_str(), "amber");
            assert_eq!(board.get(*plot).unwrap().resource.as_ref(), Some(kind));
            let band = if index < 5 { polarward } else { equatorial };
            assert!(band.contains_row(plot.0 / board.width, board.height));
        }
        let hash = |placements: &[(PlotId, ResourceKind)]| {
            placements
                .iter()
                .flat_map(|(plot, _)| plot.0.to_le_bytes().into_iter().chain([0]))
                .fold(0xcbf29ce484222325_u64, |hash, byte| {
                    (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
                })
        };
        assert_eq!(hash(&placed), 0x171c7500e12437a0);
        placed.sort_unstable_by_key(|(plot, _)| *plot);
        assert_eq!(hash(&placed), 0x1ff3190dd4859220);
    }

    pub(in crate::setup::map_profiles::stock_pangaea) struct WetDuelLandBonusEntry {
        pub board: Board,
        pub wonders: BTreeMap<WonderId, WonderInstance>,
        pub stamps: Vec<ContinentStamp>,
        pub budgets: StockResourceBudgets,
        pub rng: Rng,
        pub sea_strategics: Vec<(PlotId, ResourceKind)>,
    }

    pub(in crate::setup::map_profiles::stock_pangaea) fn wet_duel_at_land_bonus_entry()
    -> WetDuelLandBonusEntry {
        use super::super::land_strategics::tests::{
            WetDuelSeaStrategicEntry, wet_duel_at_sea_strategic_entry,
        };

        let WetDuelSeaStrategicEntry {
            mut board,
            wonders,
            stamps,
            budgets,
            mut rng,
            ..
        } = wet_duel_at_sea_strategic_entry();
        assert_eq!(rng.state, 0x3565_13c6);
        let slots = SeaResourceSlots::for_map(MapProfile::Pangaea, MapSize::Duel).unwrap();
        assert_eq!(count_coast(&board), 168);

        let sea_strategics = place_strategics(
            &mut board,
            &wonders,
            &BTreeSet::new(),
            &budgets,
            slots,
            &mut rng,
        );
        assert_eq!(rng.state, 0xeb5d_3895);

        WetDuelLandBonusEntry {
            board,
            wonders,
            stamps,
            budgets,
            rng,
            sea_strategics,
        }
    }

    #[test]
    fn wet_duel_matches_stock_sea_strategic_pass() {
        let WetDuelLandBonusEntry {
            board,
            wonders,
            stamps,
            budgets,
            rng,
            sea_strategics,
        } = wet_duel_at_land_bonus_entry();
        assert_eq!(stamps.len(), 1);
        let slots = SeaResourceSlots::for_map(MapProfile::Pangaea, MapSize::Duel).unwrap();
        let base = budgets
            .sea_occurrence(SeaPlacementPass::Strategic, count_coast(&board), slots)
            .unwrap();
        assert!((base - 0.9114).abs() < 1e-12);
        assert_eq!((15.0 * base + 300.0) as u16, 313);
        // One catalog shuffle, seven polarward scores and three equatorial scores.
        assert_draw_count(rng, 0x3565_13c6, 11);
        let oil = ResourceKind::from("oil");
        assert_eq!(
            sea_strategics,
            [(PlotId(360), oil.clone()), (PlotId(619), oil.clone())]
        );
        let [polarward, equatorial] = SeaResourceBand::ORDER;
        for ((plot, kind), band) in sea_strategics.iter().zip([polarward, equatorial]) {
            assert_eq!(board.get(*plot).unwrap().resource.as_ref(), Some(kind));
            assert!(band.contains_row(plot.0 / board.width, board.height));
            assert!(wonder_allows_generated_resource(&wonders, &board, *plot));
        }
        let hash = sea_strategics
            .iter()
            .flat_map(|(plot, _)| plot.0.to_le_bytes().into_iter().chain([45]))
            .fold(0xcbf29ce484222325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            });
        assert_eq!(hash, 0xf6b9_da0a_5090_a427);
    }
}
